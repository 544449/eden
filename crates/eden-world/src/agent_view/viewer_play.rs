//! The explorer's Effect viewer: effects played on a stand-in dummy
//! (Eden's own: the client has no effect viewer and no dummy).
//!
//! **The dummy** is a translucent cylinder the size of a standing character
//! ([`DUMMY_HEIGHT`], the agent height a link scale of 1 stands for;
//! [`DUMMY_RADIUS`], a town player's body radius) at the stage point on the
//! ground. It has no skeleton, so an effect stands at one of its
//! [`AttachPoint`]s instead of a bone, chosen by the effect model's flags as
//! the client links a warmup effect or an aura on an agent:
//!
//! - skeleton class flag `0x40` (drawn upright at the parent's position):
//!   [`AttachPoint::Ground`];
//! - a preferred link point and no geometry class flag `0x200`, or an aura
//!   (which falls back to a point): [`AttachPoint::Body`], the stand-in for
//!   the bone point;
//! - else (a ghost at the agent's position): [`AttachPoint::Ground`].
//!
//! Skeleton class flag `0x80` turns the effect to the dummy's facing. A
//! ground effect is the special-point effect's ghost, [`GROUND_REACH`] in
//! front of the dummy. "Loop" plays an effect again [`LOOP_PAUSE`] seconds
//! after its ghost went; an aura stays until stopped. A model (a prop or
//! weapon file with emitters, no table record) plays as an effect does and
//! stays until stopped too.
//!
//! **A skill** ([`skill`]) plays its composite: its effects on the caster
//! dummy, a projectile flown to a **target dummy** (a second cylinder facing
//! the caster, standing only when the skill has a target side) and the hit
//! on it, each at its time.
//!
//! **The transport** ([`transport`]): while a play is up the stage runs on
//! the viewer's clock (pause, step, speed, seek); a new play from the window
//! runs (unpaused), at the speed set.
//!
//! `EDEN_EFFECT=<effect|ground|aura|model|skill>:<id>[,<frame>[,loop]]` (Eden's check, no
//! client counterpart): at that frame (default 30) the stage plays it, for
//! the headless shots. With `EDEN_EFFECT_AT=<seconds>` it is then held at
//! that time (a paused seek; the shot needs the frames the seek runs,
//! `seconds / transport::SEEK_CHUNK`).

use eden_client::agent_model::ghost::{DURATION_FOREVER, DURATION_SEQUENCE, GhostId};
use eden_client::agent_model::projectile::ALTITUDE_RADIUS;
use eden_pathing::MapPoint;

use super::effects::EffectLoad;
use super::{GEOMETRY_GHOST_ON_AGENT, Inner, Live};

pub mod authoring;
pub mod skill;
pub mod stage;
#[cfg(test)]
mod tests;
pub mod transport;

use transport::{PlayClock, Transport, TransportCommand};

/// The headless request's variable.
pub const EFFECT_ENV: &str = "EDEN_EFFECT";
/// The time [`EFFECT_ENV`]'s play is held at, seconds.
pub const EFFECT_AT_ENV: &str = "EDEN_EFFECT_AT";
/// The target distance of [`EFFECT_ENV`]'s skill play (default: the
/// skill's own).
pub const EFFECT_DISTANCE_ENV: &str = "EDEN_EFFECT_DISTANCE";
/// The stage's look for the headless shots: `markers`, `floor`, or both.
pub const EFFECT_LOOK_ENV: &str = "EDEN_EFFECT_LOOK";
/// A live edit for the headless shots ([`authoring::parse_edit`]), e.g.
/// `0:size=2,rate=3`.
pub const EFFECT_EDIT_ENV: &str = "EDEN_EFFECT_EDIT";
/// The emitters held off for the headless shots, a bit per flat emitter
/// ([`authoring`]), decimal or `0x` hex.
pub const EFFECT_MUTE_ENV: &str = "EDEN_EFFECT_MUTE";
/// The frame [`EFFECT_ENV`] plays at when it names none.
const ENV_FRAME: u32 = 30;
/// Seconds between a looped effect's end and its next play.
pub const LOOP_PAUSE: f32 = 0.5;
/// How far in front of the dummy a ground effect stands, world units.
pub const GROUND_REACH: f32 = 120.0;
/// The dummy's height, world units: the agent height a link scale of 1
/// stands for (`eden_client::agent_model::link::LINK_SCALE_HEIGHT`).
pub const DUMMY_HEIGHT: f32 = eden_client::agent_model::link::LINK_SCALE_HEIGHT;
/// The dummy's radius, world units: a town player's body radius.
pub const DUMMY_RADIUS: f32 = 12.0;
/// The dummy's facing: `+x`.
pub const DUMMY_FACING: [f32; 2] = [1.0, 0.0];
/// The dummy's sides around.
const DUMMY_SIDES: u16 = 24;
/// The dummy's colour, added over what is behind it.
const DUMMY_COLOUR: [f32; 3] = [0.10, 0.16, 0.24];
/// Skeleton class flag: drawn upright at the parent's position.
const SKELETON_UPRIGHT: u32 = 0x40;
/// Skeleton class flag: turned to the parent's facing.
const SKELETON_TURNED: u32 = 0x80;

/// Where on the dummy an effect stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachPoint {
    /// Its foot, on the ground.
    Ground,
    /// Half its height up.
    Body,
    /// Its top.
    Overhead,
    /// The projectiles' start: three quarters up, its radius in front.
    Launch,
}

impl AttachPoint {
    /// The point for a dummy standing at `foot` facing `facing` (up is `−Z`).
    pub fn at(self, foot: [f32; 3], facing: [f32; 2]) -> [f32; 3] {
        let [x, y, z] = foot;
        match self {
            Self::Ground => foot,
            Self::Body => [x, y, z - DUMMY_HEIGHT * 0.5],
            Self::Overhead => [x, y, z - DUMMY_HEIGHT],
            Self::Launch => [
                x + facing[0] * DUMMY_RADIUS,
                y + facing[1] * DUMMY_RADIUS,
                z - DUMMY_HEIGHT * 0.75,
            ],
        }
    }

    /// Where an effect model stands on the dummy (module docs).
    pub const fn for_model(
        skeleton_class_flags: u32,
        geometry_class_flags: u32,
        preferred_link_point: bool,
        aura: bool,
    ) -> Self {
        if skeleton_class_flags & SKELETON_UPRIGHT != 0 {
            Self::Ground
        } else if aura
            || (preferred_link_point && geometry_class_flags & GEOMETRY_GHOST_ON_AGENT == 0)
        {
            Self::Body
        } else {
            Self::Ground
        }
    }
}

/// What is played.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewerEffect {
    /// An effect table id on the dummy.
    Effect(u32),
    /// An effect table id on the ground in front of the dummy.
    Ground(u32),
    /// An aura table id on the dummy, until stopped.
    Aura(u32),
    /// A model file on the dummy, until stopped.
    Model(u32),
    /// A skill's composite ([`ViewerState::set_skill`]; the env's from the
    /// skill table at its default distance).
    Skill(u32),
}

impl ViewerEffect {
    /// It stays until stopped.
    pub const fn stays(self) -> bool {
        matches!(self, Self::Aura(_) | Self::Model(_))
    }
}

/// One play request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayRequest {
    /// The effect.
    pub effect: ViewerEffect,
    /// Played again after it ends (an aura stays on regardless).
    pub looping: bool,
    /// Where on the dummy, over the model's own pick (`None`: its pick).
    pub attach: Option<AttachPoint>,
}

impl PlayRequest {
    /// [`EFFECT_ENV`]'s text: the request and its frame.
    pub fn parse_env(text: &str) -> Result<(Self, u32), String> {
        let wanted = || {
            format!(
                "{EFFECT_ENV} wants <effect|ground|aura|model|skill>:<id>[,<frame>[,loop]]; \
                 got {text:?}"
            )
        };
        let (kind, rest) = text.trim().split_once(':').ok_or_else(wanted)?;
        let mut fields = rest.split(',').map(str::trim);
        let id = fields.next().and_then(parse_number).ok_or_else(wanted)?;
        let frame = match fields.next() {
            None | Some("") => ENV_FRAME,
            Some(frame) => frame.parse().map_err(|_| wanted())?,
        };
        let looping = match fields.next() {
            None => false,
            Some("loop") => true,
            Some(_) => return Err(wanted()),
        };
        let effect = match kind.trim() {
            "effect" => ViewerEffect::Effect(id),
            "ground" => ViewerEffect::Ground(id),
            "aura" => ViewerEffect::Aura(id),
            "model" => ViewerEffect::Model(id),
            "skill" => ViewerEffect::Skill(id),
            _ => return Err(wanted()),
        };
        let request = Self {
            effect,
            looping,
            attach: None,
        };
        Ok((request, frame))
    }
}

/// A decimal or `0x` hex number.
fn parse_number(text: &str) -> Option<u32> {
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

/// What the window asks of the view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ViewerCommand {
    /// Stand the dummy at this ground point (the play in progress stops).
    Stage([f32; 2]),
    /// Stop what plays, then play this.
    Play(PlayRequest),
    /// Stop what plays.
    Stop,
    /// Stop, and take the dummy away (a session's view coming back).
    Clear,
    /// The clock (taken at once, not on the next frame; a seek plays the
    /// current effect again).
    Transport(TransportCommand),
    /// The stage's look (taken at once).
    Look(stage::StageLook),
    /// The emitters held off, a bit per flat emitter (taken at once;
    /// [`authoring`]).
    Mute(u64),
    /// Cloud `.0`'s live edit, by its place in the play's clouds (`None`:
    /// as authored; taken at once).
    Edit(usize, Option<eden_client::agent_model::clouds::CloudEdit>),
}

/// What the window shows of the play.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayStatus {
    /// Nothing asked.
    Idle,
    /// Its model is loading.
    Loading,
    /// A ghost of it is live.
    Playing,
    /// It played and ended, or it has no model.
    Ended,
}

/// The play in progress.
#[derive(Debug, Clone, PartialEq)]
struct Current {
    request: PlayRequest,
    /// The model file (`None`: the table names none).
    file: Option<u32>,
    /// Its ghosts, once placed.
    ghosts: Vec<GhostId>,
    /// The B dummy's ghosts (A/B), one per ghost, in the same order.
    b_ghosts: Vec<GhostId>,
    /// Placed at least once.
    placed: bool,
    /// Its model was refused.
    refused: bool,
    /// Seconds since its last ghost went.
    since_end: f32,
    /// Seconds on the viewer's clock since its ghost was last placed.
    elapsed: f32,
    /// Its sequence's length, seconds.
    length: f32,
}

/// The viewer's state on [`Live`].
#[derive(Debug, Default)]
pub struct ViewerState {
    commands: Vec<ViewerCommand>,
    current: Option<Current>,
    /// The dummy's foot on the ground, once staged.
    foot: Option<[f32; 3]>,
    /// The cylinder's part in the scene and the foot it stands at.
    part: Option<(eden_render::PartId, [f32; 3])>,
    /// The cylinder's part while taken away ([`ViewerCommand::Clear`]).
    hidden: Option<eden_render::PartId>,
    /// [`EFFECT_ENV`]'s request and the frames until it is issued.
    env: Option<(PlayRequest, u32)>,
    /// The viewer's clock.
    transport: Transport,
    /// [`EFFECT_AT_ENV`]'s time.
    env_at: Option<f32>,
    /// The composite a skill play plays, and its progress.
    skill: Option<skill::SkillPlay>,
    /// The target dummy's foot, while a skill play has a target.
    target_foot: Option<[f32; 3]>,
    /// The target's cylinder and the foot it stands at.
    target_part: Option<(eden_render::PartId, [f32; 3])>,
    /// The target's cylinder while taken away.
    target_hidden: Option<eden_render::PartId>,
    /// The A/B dummy's foot (B: the edited copy), while the look asks for
    /// it ([`stage::StageLook::ab`]), its cylinder and that cylinder while
    /// taken away.
    ab_foot: Option<[f32; 3]>,
    ab_part: Option<(eden_render::PartId, [f32; 3])>,
    ab_hidden: Option<eden_render::PartId>,
    /// The dummy's facing, once a skill play turned it (`None`:
    /// [`DUMMY_FACING`]).
    heading: Option<[f32; 2]>,
    /// The skill play's area ring, triangles.
    ring: Vec<eden_render::scene::particles::ParticleVertex>,
    /// The area's point out at the distance (no target dummy).
    area_point: Option<[f32; 3]>,
    /// The stage's look.
    look: stage::StageLook,
    /// The play's live numbers, this frame.
    stats: stage::StageStats,
    /// This frame's overlay triangles: the area ring and the look.
    overlay: Vec<eden_render::scene::particles::ParticleVertex>,
    /// The playing effect's clouds, read once per play.
    authoring: Option<std::sync::Arc<authoring::Authoring>>,
    /// When each emitter emitted.
    bands: authoring::Bands,
    /// The emitters held off.
    mute: u64,
    /// The live edits, by the play's cloud.
    edits: Vec<Option<eden_client::agent_model::clouds::CloudEdit>>,
}

impl ViewerState {
    /// Staged at `at` (`None`: no dummy yet), with [`EFFECT_ENV`]'s request
    /// when it is set (a bad value is said once).
    pub fn staged(at: Option<[f32; 2]>) -> Self {
        let env =
            std::env::var(EFFECT_ENV)
                .ok()
                .and_then(|text| match PlayRequest::parse_env(&text) {
                    Ok(parsed) => Some(parsed),
                    Err(message) => {
                        eden_base::report(&format_args!("{message}"));
                        None
                    }
                });
        let env_at = std::env::var(EFFECT_AT_ENV).ok().and_then(|text| {
            let at = text
                .trim()
                .parse::<f32>()
                .ok()
                .filter(|at| at.is_finite() && *at >= 0.0);
            if at.is_none() {
                eden_base::report(&format_args!("{EFFECT_AT_ENV} wants seconds; got {text:?}"));
            }
            at
        });
        Self {
            commands: at.map(ViewerCommand::Stage).into_iter().collect(),
            env,
            env_at,
            look: std::env::var(EFFECT_LOOK_ENV).map_or_else(
                |_| stage::StageLook::default(),
                |t| stage::StageLook {
                    markers: t.contains("markers"),
                    floor: t.contains("floor"),
                    ab: t.contains("ab"),
                },
            ),
            edits: std::env::var(EFFECT_EDIT_ENV)
                .ok()
                .map_or_else(Vec::new, |t| {
                    let mut edits = Vec::new();
                    match authoring::parse_edit(&t) {
                        Ok((cloud, edit)) => authoring::set_edit(&mut edits, cloud, Some(edit)),
                        Err(message) => eden_base::report(&format_args!("{message}")),
                    }
                    edits
                }),
            mute: std::env::var(EFFECT_MUTE_ENV).ok().map_or(0, |t| {
                let t = t.trim();
                t.strip_prefix("0x")
                    .map_or_else(|| t.parse().ok(), |hex| u64::from_str_radix(hex, 16).ok())
                    .unwrap_or(0)
            }),
            ..Self::default()
        }
    }

    /// Queues `command` for the next frame; a clock command is taken now.
    pub fn push(&mut self, command: ViewerCommand) {
        match command {
            ViewerCommand::Transport(clock) => {
                self.transport.apply(clock);
                if let (TransportCommand::Seek(_), Some(current)) = (clock, self.current.as_ref()) {
                    self.commands.push(ViewerCommand::Play(current.request));
                }
            }
            ViewerCommand::Play(_) => {
                self.transport.apply(TransportCommand::Pause(false));
                self.commands.push(command);
            }
            ViewerCommand::Look(look) => {
                // A/B on or off plays the effect again, both sides at once.
                let replay = look.ab != self.look.ab;
                self.look = look;
                if let Some(current) = self.current.as_ref().filter(|_| replay) {
                    self.commands.push(ViewerCommand::Play(current.request));
                }
            }
            ViewerCommand::Mute(bits) => self.mute = bits,
            ViewerCommand::Edit(cloud, edit) => authoring::set_edit(&mut self.edits, cloud, edit),
            ViewerCommand::Stage(_) | ViewerCommand::Stop | ViewerCommand::Clear => {
                self.commands.push(command);
            }
        }
    }

    /// This frame's seconds for `wall` seconds of the wall clock: the
    /// viewer's clock while a play is up ([`Transport::frame_dt`]).
    pub fn frame_dt(&mut self, wall: f32) -> f32 {
        match self.current.as_ref() {
            Some(current) => self.transport.frame_dt(wall, current.placed),
            None => wall,
        }
    }

    /// The play's clock, while a play is up.
    pub fn clock(&self) -> Option<PlayClock> {
        let current = self.current.as_ref()?;
        Some(PlayClock {
            elapsed: current.elapsed,
            length: current.length,
            paused: self.transport.paused,
            speed: self.transport.speed,
            seeking: self.transport.seeking(),
        })
    }

    /// The dummy's foot, once staged.
    pub const fn foot(&self) -> Option<[f32; 3]> {
        self.foot
    }

    /// The dummy's facing.
    pub fn facing(&self) -> [f32; 2] {
        self.heading.unwrap_or(DUMMY_FACING)
    }

    /// The target dummy's foot, else the area's point out at the distance,
    /// while a skill play has one.
    pub fn target_foot(&self) -> Option<[f32; 3]> {
        self.target_foot.or(self.area_point)
    }

    /// This frame's overlay triangles (drawn as the ground rings): the area
    /// ring, the floor discs, the attach markers.
    pub fn overlay(&self) -> &[eden_render::scene::particles::ParticleVertex] {
        &self.overlay
    }

    /// The play's live numbers.
    pub const fn stats(&self) -> stage::StageStats {
        self.stats
    }

    /// The playing effect's clouds and when its emitters emitted.
    pub fn authoring(&self) -> authoring::AuthoringFrame {
        authoring::AuthoringFrame {
            view: self.authoring.clone(),
            spans: self.bands.spans.clone(),
        }
    }

    /// The skill play's event lengths, once fired (empty with no skill
    /// play up).
    pub fn skill_lengths(&self) -> Vec<Option<f32>> {
        let skill = self
            .current
            .as_ref()
            .is_some_and(|c| matches!(c.request.effect, ViewerEffect::Skill(_)));
        match (skill, self.skill.as_ref()) {
            (true, Some(plan)) => plan.lengths().to_vec(),
            _ => Vec::new(),
        }
    }

    /// The composite the next [`ViewerEffect::Skill`] play plays.
    pub fn set_skill(&mut self, composite: eden_client::effect_index::compose::Composite) {
        self.skill = Some(skill::SkillPlay::new(composite));
    }
}

/// The status of a play by what is known of it.
#[allow(clippy::fn_params_excessive_bools, reason = "four independent flags")]
pub const fn status_of(file: bool, live: bool, placed: bool, refused: bool) -> PlayStatus {
    if live {
        PlayStatus::Playing
    } else if !file || refused || placed {
        PlayStatus::Ended
    } else {
        PlayStatus::Loading
    }
}

/// The file a request's model comes from: the effect table's (the tame
/// model when `tame`), else the aura table's.
fn request_file(effect: ViewerEffect, tame: bool) -> Option<u32> {
    match effect {
        ViewerEffect::Effect(id) | ViewerEffect::Ground(id) => {
            super::effects::effect_table().and_then(|t| t.file(id, tame))
        }
        ViewerEffect::Aura(id) => super::aura_link::aura_file(id),
        ViewerEffect::Model(file) => Some(file),
        ViewerEffect::Skill(_) => None,
    }
}

impl Live {
    /// The window's status for the play in progress.
    pub(super) fn viewer_status(&self) -> PlayStatus {
        let Some(current) = self.viewer.current.as_ref() else {
            return PlayStatus::Idle;
        };
        if matches!(current.request.effect, ViewerEffect::Skill(_)) {
            return self.skill_status();
        }
        let live = current
            .ghosts
            .iter()
            .any(|&id| self.ghosts.get(id).is_some());
        status_of(
            current.file.is_some(),
            live,
            current.placed,
            current.refused,
        )
    }

    /// The frame's viewer step: [`EFFECT_ENV`]'s request when due, the
    /// window's commands, a play whose model came back, the loop, then the
    /// dummy's cylinder.
    pub(super) fn viewer_frame(&mut self, inner: &Inner, scene: &mut eden_render::Scene, dt: f32) {
        if let Some((request, frames)) = self.viewer.env.as_mut() {
            if *frames == 0 {
                let request = *request;
                self.viewer.env = None;
                self.viewer.push(ViewerCommand::Play(request));
                if let Some(at) = self.viewer.env_at {
                    // No play up yet: the seek waits for this one's ghost.
                    for clock in [TransportCommand::Pause(true), TransportCommand::Seek(at)] {
                        self.viewer.push(ViewerCommand::Transport(clock));
                    }
                }
            } else {
                *frames = frames.saturating_sub(1);
            }
        }
        for command in std::mem::take(&mut self.viewer.commands) {
            self.viewer_stop();
            match command {
                ViewerCommand::Stage([x, y]) => {
                    let z = inner.pick.as_deref().map_or(0.0, |pick| {
                        pick.altitude(MapPoint::new(x, y, 0), ALTITUDE_RADIUS)
                    });
                    self.viewer.foot = Some([x, y, z]);
                }
                ViewerCommand::Play(request) => {
                    let file = request_file(request.effect, self.content_tame);
                    let is_skill = if let ViewerEffect::Skill(id) = request.effect {
                        self.viewer_skill_plan(id);
                        true
                    } else {
                        false
                    };
                    if file.is_none() && !is_skill {
                        eden_base::report(&format_args!(
                            "effect viewer: {:?} has no model",
                            request.effect
                        ));
                    }
                    self.viewer.current = Some(Current {
                        request,
                        file,
                        ghosts: Vec::new(),
                        b_ghosts: Vec::new(),
                        placed: is_skill,
                        refused: false,
                        since_end: 0.0,
                        elapsed: 0.0,
                        length: self.viewer.skill.as_ref().map_or(0.0, |s| {
                            if is_skill {
                                s.composite.last_start()
                            } else {
                                0.0
                            }
                        }),
                    });
                    if is_skill {
                        self.skill_stage(inner);
                    }
                }
                ViewerCommand::Stop
                | ViewerCommand::Transport(_)
                | ViewerCommand::Look(_)
                | ViewerCommand::Mute(_)
                | ViewerCommand::Edit(..) => {}
                ViewerCommand::Clear => self.viewer.foot = None,
            }
        }
        if let Some(current) = self.viewer.current.as_mut()
            && current.placed
        {
            current.elapsed += dt;
        }
        self.viewer.ab_foot = self
            .viewer
            .foot
            .filter(|_| self.viewer.look.ab)
            .map(|foot| {
                let [x, y] = stage::ab_xy(foot, self.viewer.facing());
                let z = inner.pick.as_deref().map_or(foot[2], |pick| {
                    pick.altitude(MapPoint::new(x, y, 0), ALTITUDE_RADIUS)
                });
                [x, y, z]
            });
        let skill = self
            .viewer
            .current
            .as_ref()
            .is_some_and(|c| matches!(c.request.effect, ViewerEffect::Skill(_)));
        if skill {
            self.skill_frame(inner, dt);
        } else {
            self.viewer_place(inner, dt);
        }
        self.viewer_cylinder(scene);
        self.viewer_stage_frame();
        self.viewer_authoring_frame(inner);
    }

    /// Places the play's ghosts once its model is back, and again when
    /// looping.
    #[allow(clippy::too_many_lines, reason = "one placement pass")]
    fn viewer_place(&mut self, inner: &Inner, dt: f32) {
        let status = self.viewer_status();
        let facing = self.viewer.facing();
        let Some(foot) = self.viewer.foot else {
            return;
        };
        let Some(current) = self.viewer.current.as_mut() else {
            return;
        };
        let due = match status {
            PlayStatus::Loading => true,
            PlayStatus::Ended if current.placed && !current.refused => {
                current.since_end += dt;
                current.request.looping
                    && current.since_end >= LOOP_PAUSE
                    && !current.request.effect.stays()
            }
            PlayStatus::Ended | PlayStatus::Idle | PlayStatus::Playing => false,
        };
        let (Some(file), true) = (current.file, due) else {
            return;
        };
        let effect = current.request.effect;
        let current_attach = current.request.attach;
        let model = match self.effect_model(inner, file) {
            EffectLoad::Loading => return,
            EffectLoad::Done(None) => {
                if let Some(current) = self.viewer.current.as_mut() {
                    current.refused = true;
                }
                return;
            }
            EffectLoad::Done(Some(model)) => model,
        };
        let aura = matches!(effect, ViewerEffect::Aura(_));
        let stays = effect.stays();
        let position = match effect {
            ViewerEffect::Ground(_) => {
                let [x, y, _] = foot;
                let at = [x + facing[0] * GROUND_REACH, y + facing[1] * GROUND_REACH];
                let z = inner.pick.as_deref().map_or(foot[2], |pick| {
                    pick.altitude(MapPoint::new(at[0], at[1], 0), ALTITUDE_RADIUS)
                });
                [at[0], at[1], z]
            }
            // A skill plays its composite (`skill`), never here.
            ViewerEffect::Effect(_)
            | ViewerEffect::Aura(_)
            | ViewerEffect::Model(_)
            | ViewerEffect::Skill(_) => {
                let attach = current_attach.unwrap_or_else(|| {
                    AttachPoint::for_model(
                        model.skeleton_class_flags,
                        model.geometry_class_flags,
                        model.preferred_link_point.is_some(),
                        aura,
                    )
                });
                attach.at(foot, facing)
            }
        };
        let duration = if stays {
            DURATION_FOREVER
        } else {
            DURATION_SEQUENCE
        };
        let id = self.ghosts.create(
            file,
            position,
            duration,
            model.sequence.as_ref(),
            model.length,
        );
        if model.skeleton_class_flags & SKELETON_TURNED != 0 {
            self.ghosts.set_direction(id, facing);
        }
        // A/B: the same play beside it on the B dummy, the same frame (one
        // clock); the live edit goes to B only.
        let b = self.viewer.ab_foot.map(|ab| {
            let at = [
                position[0] + ab[0] - foot[0],
                position[1] + ab[1] - foot[1],
                position[2] + ab[2] - foot[2],
            ];
            let b = self
                .ghosts
                .create(file, at, duration, model.sequence.as_ref(), model.length);
            if model.skeleton_class_flags & SKELETON_TURNED != 0 {
                self.ghosts.set_direction(b, facing);
            }
            b
        });
        if self.viewer.current.as_ref().is_some_and(|c| !c.placed) {
            eden_base::report(&format_args!(
                "effect viewer: {effect:?} file {file} at {position:?}, {:.2} s, flags {:#x}, \
                 {} clouds{}",
                model.length,
                model.skeleton_class_flags,
                model.clouds,
                if model.vertex_clouds {
                    ", some on a parent's vertices (none on the dummy)"
                } else {
                    ""
                }
            ));
        }
        if let Some(current) = self.viewer.current.as_mut() {
            current.ghosts.push(id);
            current.b_ghosts.extend(b);
            current.placed = true;
            current.since_end = 0.0;
            current.elapsed = 0.0;
            current.length = model.length;
        }
    }

    /// Loads or moves the dummies' cylinders (the map's prop clear takes
    /// them): the caster's at the stage, the target's while a skill play has
    /// one.
    fn viewer_cylinder(&mut self, scene: &mut eden_render::Scene) {
        let v = &mut self.viewer;
        if let Err(error) = stand_cylinder(scene, &mut v.part, &mut v.hidden, v.foot) {
            eden_base::report(&format_args!("effect viewer: no dummy drawn: {error}"));
            v.foot = None;
        }
        let ab = v.foot.and(v.ab_foot);
        if let Err(error) = stand_cylinder(scene, &mut v.ab_part, &mut v.ab_hidden, ab) {
            eden_base::report(&format_args!("effect viewer: no B dummy drawn: {error}"));
            v.ab_foot = None;
        }
        let target = v.foot.and(v.target_foot);
        if let Err(error) = stand_cylinder(scene, &mut v.target_part, &mut v.target_hidden, target)
        {
            eden_base::report(&format_args!("effect viewer: no target drawn: {error}"));
            v.target_foot = None;
        }
    }

    /// The skill play's composite: the window's, else (the env's request)
    /// the skill table's at its default distance.
    fn viewer_skill_plan(&mut self, id: u32) {
        use eden_client::effect_index::compose::{SkillShape, compose, default_distance};
        if let Some(plan) = self.viewer.skill.as_mut() {
            plan.rewind();
            return;
        }
        let record = eden_base::game_exe::program()
            .and_then(|exe| eden_client::skill::SkillData::from_exe(&exe).ok())
            .and_then(|skills| {
                skills
                    .get(eden_client::skill::SkillId(id))
                    .map(SkillShape::of)
            })
            .map(|shape| {
                let limit = super::effects::effect_table()
                    .map_or(u32::MAX, |t| u32::try_from(t.len()).unwrap_or(u32::MAX));
                shape.with_effect_limit(limit)
            });
        let Some(shape) = record else {
            eden_base::report(&format_args!(
                "effect viewer: no skill {id} in the skill table"
            ));
            return;
        };
        let distance = std::env::var(EFFECT_DISTANCE_ENV)
            .ok()
            .and_then(|text| text.trim().parse::<f32>().ok())
            .filter(|d| d.is_finite())
            .unwrap_or_else(|| default_distance(&shape));
        let composite = compose(&shape, distance, &[]);
        eden_base::report(&format_args!(
            "effect viewer: skill {id}: {} effects, target {}, distance {:.0}, flight {:.2} s",
            composite.events.len(),
            composite.target,
            composite.distance,
            composite.flight
        ));
        self.viewer.skill = Some(skill::SkillPlay::new(composite));
    }

    /// Ends the play in progress: its ghosts go and an aura's link with them.
    fn viewer_stop(&mut self) {
        self.viewer.target_foot = None;
        self.viewer.ring.clear();
        self.viewer.area_point = None;
        let Some(current) = self.viewer.current.take() else {
            return;
        };
        self.projectiles
            .retain(|(id, _)| !current.ghosts.contains(id));
        for id in current.ghosts.into_iter().chain(current.b_ghosts) {
            self.ghosts.destroy(id);
        }
    }
}

/// Loads, moves, hides or shows one dummy cylinder in `slot` for `foot`
/// (`None`: hidden; the scene keeps a part until its subject clears).
#[allow(clippy::float_cmp, reason = "the same stored value")]
fn stand_cylinder(
    scene: &mut eden_render::Scene,
    slot: &mut Option<(eden_render::PartId, [f32; 3])>,
    hidden: &mut Option<eden_render::PartId>,
    foot: Option<[f32; 3]>,
) -> Result<(), String> {
    use eden_render::scene::stand_in::Cylinder;
    let cylinder = Cylinder {
        radius: DUMMY_RADIUS,
        height: DUMMY_HEIGHT,
        sides: DUMMY_SIDES,
    };
    let Some(foot) = foot else {
        if let Some((part, _)) = slot.take() {
            let _ = scene.set_opacity(part, 0.0);
            *hidden = Some(part);
        }
        return Ok(());
    };
    if let Some(part) = hidden.take() {
        let _ = scene.set_opacity(part, 1.0);
        *slot = Some((part, [f32::NAN; 3]));
    }
    match *slot {
        Some((_, drawn)) if drawn == foot => {}
        Some((part, _)) => {
            let (min, max) = cylinder.bounds_at(foot);
            *slot = scene
                .set_transform(part, Cylinder::transform_at(foot), min, max)
                .then_some((part, foot));
        }
        None => {
            let appearance = eden_render::PartAppearance {
                base_colour: DUMMY_COLOUR,
                atlas: None,
                blend: Some(eden_render::Blend {
                    src: eden_render::BlendFactor::One,
                    dst: eden_render::BlendFactor::One,
                }),
                alpha_test: None,
            };
            let part = scene
                .load_cylinder(eden_render::Subject::Agents, cylinder, foot, appearance)
                .map_err(|error| error.to_string())?;
            *slot = Some((part, foot));
        }
    }
    Ok(())
}
