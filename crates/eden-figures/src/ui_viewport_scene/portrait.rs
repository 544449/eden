//! Zoom presets and the cameras of heads and portraits.

use std::collections::BTreeMap;

use eden_client::CharacterGeometry;
use eden_render::ui_viewport::{BuiltScene, SceneBuilder};
use eden_render::{RenderError, ScenePose};

use super::camera::{
    DollCamera, EYE_DISTANCE, EYE_HORIZONTAL_AT_0, EYE_RISE_AT_0, FOV_AT_0, MIN_ZOOM_FOV, RestView,
};
use super::doll::{DOLL_FRAMING, build_model_doll, load_doll};
use super::doll_motion;

/// One row of the doll zoom step's preset table. The zoomed eye height is 0 in
/// every row used here, as Eden's zoom-1 eye is level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZoomPreset {
    /// The model point taken when the model has no bounding sphere.
    pub(super) point: u32,
    /// Subtracted from the point's `z` (so it rises: `−Z` is up).
    rise: f32,
    /// The zoomed fov; infinite = fit the model.
    pub(super) fov: f32,
    /// The doll turns to the point's direction (the zoom message writes the yaw
    /// `atan2(−dir.y, −dir.x)`).
    turn: bool,
}

/// Row 3, the posse dolls': point `0x9a20`, rise 0.1, fov fitted.
pub(super) const HEAD_PRESET: ZoomPreset = ZoomPreset {
    point: 0x9a20,
    rise: 0.1,
    fov: f32::INFINITY,
    turn: false,
};

/// Row 1 (`{0x8ebf, −13.5, 0.51, 0, 1}`), the guild emblemer's doll at
/// create and every second zoom press: point `0x8ebf` lowered 13.5, 29.2°,
/// the doll turned to the point's direction.
pub(super) const CAPE_PRESET: ZoomPreset = ZoomPreset {
    point: 0x8ebf,
    rise: -13.5,
    fov: 0.51,
    turn: true,
};

/// Row 6 (`{0x2483cc, 34, 0.9075713, 0, 0}`), the emblemer's other zoom:
/// point `0x2483cc` raised 34, 52°, no turn.
pub(super) const FIGURE_PRESET: ZoomPreset = ZoomPreset {
    point: 0x0024_83cc,
    rise: 34.0,
    fov: FOV_AT_0,
    turn: false,
};

/// doll zoom row `n` of the rows Eden reads (1, 3 and 6).
pub fn zoom_preset(n: u32) -> Option<ZoomPreset> {
    match n {
        1 => Some(CAPE_PRESET),
        3 => Some(HEAD_PRESET),
        6 => Some(FIGURE_PRESET),
        _ => None,
    }
}

/// The points a model doll keeps for [`Doll::zoom`]: the presets' own.
const ZOOM_POINTS: [u32; 3] = [CAPE_PRESET.point, FIGURE_PRESET.point, HEAD_PRESET.point];

/// The hair stylist preview's input preset: its create sends its doll
/// `0x5d {1, 1, 3}` (drag rotation on, input preset 3) and `0x62 {3, 1}`,
/// so the doll opens at zoom 1 on [`HEAD_PRESET`] (`Doll::zoom_in`).
pub const HAIR_INPUT_PRESET: u32 = 3;

/// An action point at rest: position and direction (`W · (0, 1, 0)`,
/// unnormalised), as the client's.
pub(super) type PointFrame = ([f32; 3], [f32; 3]);

/// The zoom step's fit without a sphere: this share of the drop from the
/// point to cylinder slot 1's top.
const FIT_CYLINDER_SHARE: f32 = 0.7;

/// The zoom step reads cylinder slot 1 for the fit without a sphere.
pub(super) const FIT_CYLINDER: usize = 1;

/// The posse doll's camera: zoom step 3 with no input preset, re-fitted each
/// frame:
/// - target: the bounding sphere's centre (the bounding sphere `(2)`),
///   else [`HEAD_PRESET`]'s point (the first; `(0, 0, 0)` when none) less
///   its rise;
/// - fov (the preset's is infinite): `max(2·atan2(r, 110), 10°)`, `r` the
///   sphere's radius, else `0.7 · |−top − point.z|` with cylinder slot 1's
///   top;
/// - zoom 0 (the preset is not the input one): the eye `110 · 0.99254614` out at
///   `yaw` and 13.405627 above.
///
/// This one is the still doll's: the rest pose, unscaled, as Eden draws it.
/// The player skeleton has no sphere point.
pub fn portrait_camera(character: &CharacterGeometry, yaw: f32) -> (ScenePose, f32) {
    head_camera(
        character.bounding_sphere(),
        character.action_point(HEAD_PRESET.point),
        character.bounding_cylinder(FIT_CYLINDER),
        yaw,
    )
}

/// [`portrait_camera`] for a doll that plays its idle: the action-point
/// query reads the model as it is drawn, so the point is `posed` (the drawn
/// model's [`HEAD_PRESET`] point, at its scale) and the cylinder's top is
/// taken at the model's `scale`. The idle stands lower than the rest pose
/// (a player's head point about 3.6 units), which the rest pose's point
/// framed at the frame's bottom edge. The rest reading is [`rest_reading`]'s.
pub fn posed_portrait_camera(
    (sphere, point, cylinder): RestReading,
    posed: Posed,
    scale: f32,
    yaw: f32,
) -> (ScenePose, f32) {
    posed_head_camera(sphere, (posed, point), cylinder, scale, yaw)
}

/// The drawn model's points the zoom step reads: the sphere's centre point
/// and [`HEAD_PRESET`]'s, each `None` when the drawn model has none.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Posed {
    /// The bounding sphere's point ([`eden_client::geometry::SPHERE_POINT`]).
    pub sphere: Option<[f32; 3]>,
    /// [`HEAD_PRESET`]'s point.
    pub head: Option<[f32; 3]>,
}

/// What the head camera reads of a model at rest: the bounding sphere,
/// [`HEAD_PRESET`]'s point and cylinder slot 1.
pub type RestReading = (Option<([f32; 3], f32)>, Option<[f32; 3]>, Option<[f32; 3]>);

/// [`RestReading`] off the drawn `model`'s skeleton: what
/// `CharacterGeometry`'s sphere, point and cylinder give for the same
/// subject, without decoding it a second time.
pub fn rest_reading(model: &eden_client::agent_model::AgentModel) -> RestReading {
    use eden_client::geometry::{SPHERE_BOUND, SPHERE_POINT};
    let one_sphere_point = model.skeleton().is_some_and(|skeleton| {
        let points = skeleton.action_points();
        points.iter().filter(|p| p.id == SPHERE_POINT).count() == 1
    });
    let sphere = model
        .rest_point(SPHERE_POINT)
        .filter(|_| one_sphere_point)
        .zip(
            model
                .bounding_cylinder(SPHERE_BOUND)
                .map(|[radius, ..]| radius),
        );
    (
        sphere,
        model.rest_point(HEAD_PRESET.point),
        model.bounding_cylinder(FIT_CYLINDER),
    )
}

/// [`posed_portrait_camera`] over what it reads: the sphere, the points
/// `(posed, at rest)`, cylinder slot 1 at rest and the model's scale. The
/// zoom step animates the model to its first frame before it reads: the
/// sphere's centre is the posed sphere point and its radius is taken at the
/// model's scale (the zoom step multiplies it by the model scale). With no
/// posed point it is the rest pose's camera ([`head_camera`]) unchanged.
pub(super) fn posed_head_camera(
    sphere: Option<([f32; 3], f32)>,
    (posed, rest): (Posed, Option<[f32; 3]>),
    cylinder: Option<[f32; 3]>,
    scale: f32,
    yaw: f32,
) -> (ScenePose, f32) {
    let sphere = sphere.map(|(centre, radius)| (posed.sphere.unwrap_or(centre), radius * scale));
    match posed.head {
        Some(point) => head_camera(
            sphere,
            Some(point),
            cylinder.map(|c| c.map(|v| v * scale)),
            yaw,
        ),
        None => head_camera(sphere, rest, cylinder, yaw),
    }
}

/// [`portrait_camera`] over what it reads of the model: the sphere
/// `(centre, radius)`, [`HEAD_PRESET`]'s point and cylinder slot 1
/// `[radius, top, bottom]`.
pub(super) fn head_camera(
    sphere: Option<([f32; 3], f32)>,
    point: Option<[f32; 3]>,
    cylinder: Option<[f32; 3]>,
    yaw: f32,
) -> (ScenePose, f32) {
    let point = point.map(|at| (at, POINT_FORWARD));
    let (view, yaw) = process_zoom(HEAD_PRESET, sphere, point, cylinder, yaw);
    (rest_pose(view.target, yaw), view.fov)
}

/// The zoom step's stand-in direction when the model has no such point
/// (`(0, 1, 0)`, with the point `(0, 0, 0)`).
const POINT_FORWARD: [f32; 3] = [0.0, 1.0, 0.0];

/// The doll's zoom step `(preset)` over what it reads of
/// the model: the sphere `(centre, radius)` (the bounding sphere `(2)`),
/// the preset's point `(position, direction)` (the action-point query's
/// first; `(0, 0, 0)` and `(0, 1, 0)` when there is none) and cylinder
/// slot 1. Returns the target and fov, and the yaw the zoom message leaves (`yaw`
/// unless the preset turns).
///
/// - target: the sphere's centre; with none, the point less the preset's
///   rise in `z`;
/// - fov: the preset's; an infinite one fitted as
///   `max(2·atan2(r, 110), 10°)`, `r` the sphere's radius, else `0.7 ·
///   |−top − point.z|`;
/// - turn: `atan2(−dir.y, −dir.x)` (the zoom message springs to it from the
///   nearest turn; Eden sets it).
pub(super) fn process_zoom(
    preset: ZoomPreset,
    sphere: Option<([f32; 3], f32)>,
    point: Option<PointFrame>,
    cylinder: Option<[f32; 3]>,
    yaw: f32,
) -> (RestView, f32) {
    let fit = |r: f32| (2.0 * r.atan2(EYE_DISTANCE)).max(MIN_ZOOM_FOV);
    let (at, direction) = point.unwrap_or(([0.0; 3], POINT_FORWARD));
    // A turning preset over a sphere keeps the sphere's centre too
    // (the bounding sphere wrote it; the point gives the direction).
    let (target, fitted) = if let Some((centre, radius)) = sphere {
        (centre, fit(radius))
    } else {
        let target = [at[0], at[1], at[2] - preset.rise];
        let r = cylinder.map_or(0.0, |[_, top, _]| (-top - at[2]).abs() * FIT_CYLINDER_SHARE);
        (target, fit(r))
    };
    let fov = if preset.fov.is_finite() {
        preset.fov
    } else {
        fitted
    };
    let yaw = if preset.turn {
        (-direction[1]).atan2(-direction[0])
    } else {
        yaw
    };
    (RestView { target, fov }, yaw)
}

/// The view at zoom 0: the eye `110 · 0.99254614` out at `yaw` and 13.405627
/// above `target`.
fn rest_pose(target: [f32; 3], yaw: f32) -> ScenePose {
    let (s, c) = yaw.sin_cos();
    let reach = EYE_DISTANCE * EYE_HORIZONTAL_AT_0;
    let eye = [
        target[0] + c * reach,
        target[1] + s * reach,
        target[2] + EYE_RISE_AT_0,
    ];
    ScenePose { eye, target }
}

/// `model`'s [`ZOOM_POINTS`] at rest, placed as `load_doll_model` draws it
/// (`placement`): each point's first in table order.
pub(super) fn zoom_points(
    model: &eden_client::agent_model::AgentModel,
    placement: &eden_client::agent_model::Placement,
) -> BTreeMap<u32, PointFrame> {
    let Some(skeleton) = model.skeleton() else {
        return BTreeMap::new();
    };
    let frames = model.action_point_frames_at(i32::MIN, placement.root());
    ZOOM_POINTS
        .iter()
        .filter_map(|&id| {
            let at = skeleton.action_points().iter().position(|p| p.id == id)?;
            let rows = frames.get(at)?.rows;
            let position = [rows[0][3], rows[1][3], rows[2][3]];
            let direction = [rows[0][1], rows[1][1], rows[2][1]];
            Some((id, (position, direction)))
        })
        .collect()
}

/// The model scale `key` stands at: a player's appearance height (Body
/// Scale), 1 for any other subject.
pub fn key_scale(key: &eden_client::agent_model::ModelKey) -> f32 {
    match &key.kind {
        eden_client::agent_model::AgentKind::Player { appearance, .. } => {
            eden_client::ui_creation::appearance_scale(*appearance)
        }
        _ => 1.0,
    }
}

/// Whether `wanted` is `shown` with only its appearance height changed.
/// The client keeps the composite on a height change; the doll rescales
/// (`Doll::set_scale`) instead of building again.
pub fn rescales_only(
    shown: &eden_client::agent_model::ModelKey,
    wanted: &eden_client::agent_model::ModelKey,
) -> bool {
    use eden_client::agent_model::AgentKind;
    use eden_client::armory::style::{StyleChange, restyle};
    let (
        AgentKind::Player {
            appearance: a,
            worn: worn_a,
        },
        AgentKind::Player {
            appearance: b,
            worn: worn_b,
        },
    ) = (&shown.kind, &wanted.kind)
    else {
        return false;
    };
    let level = |word: u32| restyle(word, StyleChange::Height(0));
    a != b
        && worn_a == worn_b
        && shown.cape == wanted.cape
        && level(*a).is_some()
        && level(*a) == level(*b)
}

/// A posse doll built off the frame on the model path, for the composition root
/// to show and animate.
#[derive(Debug)]
pub struct BuiltPortrait {
    /// The scene.
    pub scene: BuiltScene,
    /// The head camera ([`portrait_camera`], its fov as the cell takes it).
    pub pose: ScenePose,
    /// See [`Self::pose`].
    pub fov_y: f32,
    /// Its animation: the doll's render
    /// the doll animates the model by the frame's time every frame, the posse
    /// cells' as the Inventory's.
    pub motion: Option<doll_motion::DollMotion>,
}

/// A posse doll that moves: `subject` loaded as the world loads it
/// ([`build_model_doll`], its idle sequence, no items in hand), on the head
/// camera its skeleton gives ([`rest_reading`]).
///
/// # Errors
///
/// As [`build_model_doll`].
pub fn build_animated_portrait(
    builder: &SceneBuilder,
    subject: (
        eden_client::agent_model::ModelKey,
        eden_client::agent_model::AgentModel,
    ),
) -> Result<BuiltPortrait, RenderError> {
    let scale = key_scale(&subject.0);
    let rest = rest_reading(&subject.1);
    let links = eden_client::agent_model::link::Links::default();
    let built = build_model_doll(
        builder,
        Some(subject),
        (&links, Vec::new()),
        Vec::new(),
        scale,
    )?;
    // The point on the model as it is drawn: its idle's first frame.
    let point = |id| built.motion.as_ref().and_then(|m| m.point(id));
    let posed = Posed {
        sphere: point(eden_client::geometry::SPHERE_POINT),
        head: point(HEAD_PRESET.point),
    };
    let (pose, fov) = posed_portrait_camera(rest, posed, scale, DollCamera::default().yaw);
    Ok(BuiltPortrait {
        scene: built.scene,
        pose,
        fov_y: portrait_fov_y(fov),
        motion: built.motion,
    })
}

/// A posse doll's scene, loaded by `builder` on this thread, on the head
/// camera ([`portrait_camera`]): the posse roster frame's agent add
/// sends its agent doll frame `0x68 {0, 0, 0xe}` — no
/// input zoom — and `0x6a {3, 1}`, which reaches the doll as `0x62`
/// the zoom message `(3, snap)`. The camera never moves: shown as it is built.
///
/// # Errors
///
/// As `Doll::load`.
pub fn build_portrait(
    builder: &SceneBuilder,
    character: &CharacterGeometry,
) -> Result<BuiltScene, RenderError> {
    let camera = DollCamera::default();
    builder.scene(DOLL_FRAMING, camera.rig(), |scene| {
        load_doll(scene, Some(character))?;
        let (pose, fov) = portrait_camera(character, camera.yaw);
        scene.set_pose(Some(pose));
        scene.set_fov_y_radians(portrait_fov_y(fov));
        Ok(())
    })
}

/// The portrait's vertical field of view for the client's `fov`.
/// The client takes `fov` across the DIAGONAL, `tan(v
/// / 2) = tan(fov / 2) / √(min(a, 1.777778)² + 1)`, `a` the frame's aspect,
/// here the posse cell's (the doll layout: `w × 1.5w`). Eden's scene takes a
/// vertical one: given `fov` as it was, the head showed 1.2 times smaller.
/// Assumed: the hero panels' square portraits (`a = 1`) share this scene, so
/// they keep the cell's framing.
pub fn portrait_fov_y(fov: f32) -> f32 {
    let aspect = 1.0 / eden_ui::game::inventory::posse::DOLL_ASPECT;
    super::doll::doll_fov_y(fov, Some(aspect))
}
