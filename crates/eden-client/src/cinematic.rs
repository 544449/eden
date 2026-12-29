//! A cinematic's playback: the script's
//! clock, its chains, the three keyed camera tracks and the generic event
//! list, Terminate versus Abort, and the camera the script derives. Pure
//! state: the composition root feeds the `254`–`261` messages and the frame
//! time, and draws what [`Cinematic::advance`] reports.
//!
//! - [`Cinematic::new`] / [`Cinematic::start`] (`259 Play`): started, the gameplay camera
//!   captured, FOV 75°.
//! - [`Cinematic::activate_chain`]: chain `n`'s commands join at `clock + time`.
//! - [`Cinematic::advance`]: the clock, the angle and FOV tracks, then the events due.
//! - [`Cinematic::advance_look_at`]: the look-at track, which needs the world.
//! - [`Effect`]: what the events show.
//! - Statement 90: a thread loop re-inserts the thread's loopable commands.
//! - [`Cinematic::terminate`] (`261`) ends once the events have played; [`Cinematic::abort`]
//!   (`254`) also clears the lists and snaps to the captured pose.
//! - [`Cinematic::camera`]: an orbit about the look-at, the FOV clamped.
//! - [`Cinematic::label`] (`258`): a character token's agent and name.
//!
//! The three keyed tracks interpolate as the client does: passed keys are freed; a key with a
//! zero flags byte is a cut, any other flags byte lerps toward it (bits `0x18`: `8` ease-in
//! `t³`, `0x10`/`0x18` ease-out `t^0.333`; the angle's bits `0x6` the yaw's turn direction, `0`
//! the shortest); 24 / 26 / 32 name the captured gameplay pose. The agent's height (statements
//! 27, 29, 31, 33) comes from the composition root's probe (scale × the bound-1 cylinder's
//! height). The camera's smoothing while a look-at lerps is
//! [`view::OverrideView`]. **Pending**: the post-process and environment
//! statements are reported, not played. The sound statements 13–19 are built
//! ([`Effect::Sound`], [`Effect::Duck`]; the composition root plays them); 15,
//! 17 and 19 positioned ([`Cinematic::sound_position`]). 40 / 41 compose the
//! speaker's line ([`speaker_line`], [`Effect::SpeakerSubtitle`]); 41's caption
//! waits for the [`CAPTION_TRIGGER`] sound trigger. The deformer statements
//! 55–58 ([`Effect::Deformer`]) and 19's lip sync ([`Effect::Sound`]'s speaker)
//! drive `agent_model::deformer`.
//!
//! Eden never skips on its own: [`Cinematic`] has no timer that ends it; only
//! `261`, `254` or the composition root's teardown do.

pub mod fade;
pub mod script;
pub mod view;

use std::collections::{BTreeMap, VecDeque};

use crate::lerp::lerp;

pub use script::{Arg, Chunks, Command, PositionToken, Script, ScriptError};
pub use view::OverrideView;

/// `flags & 1`: chain 1 has run.
pub const FLAG_CHAIN1: u32 = 0x1;
/// `flags & 4`: volumes ducked (statement 13).
pub const FLAG_DUCKED: u32 = 0x4;
/// `flags & 8`: started (the start; gates the skip count).
pub const FLAG_STARTED: u32 = 0x8;
/// `flags & 0x10`: ending (Terminate or Abort).
pub const FLAG_ENDING: u32 = 0x10;
/// `flags & 2`: the look-at lerps toward its next key.
pub const FLAG_LOOK_LERP: u32 = 0x2;

/// 75°, the FOV the start and chain 1 set.
pub const START_FOV: f32 = 1.308_997;
/// The camera's FOV bounds, 30° … 135°; outside them 75°.
pub const FOV_RANGE: (f32, f32) = (std::f32::consts::FRAC_PI_6, 2.356_194_5);
/// Statement 27: the agent's height − 80.
pub const HEIGHT_DROP: f32 = 80.0;
/// Statement 13's sound categories → sound type.
pub const DUCK_TYPES: [u32; 4] = [0, 1, 3, 4];
/// The play flag on every cinematic sound.
pub const SOUND_FLAG: u32 = 0x2000;
/// … and on a character's sound of a type without `& 3`.
pub const SOUND_FLAG_CHARACTER: u32 = 0x1_0000;
/// The ramp that stops sounds when the cinematic ends, ms.
pub const SOUND_STOP_MS: u32 = 500;
/// The ramp that restores ducked volumes when the cinematic ends, ms.
pub const DUCK_RESTORE_MS: u32 = 250;

/// The play flags for a statement's `ty` and character token.
#[must_use]
pub const fn sound_flags(ty: u32, character: bool) -> u32 {
    let mut flags = ty;
    if character && ty.trailing_zeros() >= 2 {
        flags |= SOUND_FLAG_CHARACTER;
    }
    flags | SOUND_FLAG
}

/// Template `0x2f2`: the speaker's coded name as `%str1%` and the script's coded line as
/// `%str2%`, terminated; empty when either or the result does not validate (**Eden** refuses
/// rather than draw a broken string).
#[must_use]
pub fn speaker_line(name: &[u16], line: &[u16]) -> Vec<u16> {
    use crate::agent_text::names::{naming_two, wire_name};
    wire_name(name)
        .zip(wire_name(line))
        .and_then(|(n, l)| naming_two(SPEAKER_SUBTITLE, &n, &l))
        .map_or_default(|w| w.units().to_vec())
}

/// Eden's bound on queued generic events: three times the commands the
/// largest script can hold (a command is at least 6 of its 64 KiB), so only
/// a thread looping without end reaches it.
const MAX_GENERIC_EVENTS: usize = 32 * 1024;

/// The thread loop's loopable statements.
pub const LOOPABLE: [u8; 16] = [
    1, 10, 11, 12, 34, 40, 41, 50, 51, 54, 55, 56, 57, 58, 76, 89,
];
/// A key's flags, from the wire's flags byte: lerp toward this key.
const KEY_LERP: u32 = 0x20;
/// … ease-in, `t³` (wire bits `0x18` = 8).
const KEY_EASE_IN: u32 = 0x1;
/// … ease-out, `t^0.333` (wire bits `0x18` = `0x10` or `0x18`).
const KEY_EASE_OUT: u32 = 0x8;
/// … the yaw turns down (wire bits `0x6` = 2).
const KEY_YAW_DOWN: u32 = 0x2;
/// … the yaw turns up (wire bits `0x6` = 4 or 6).
const KEY_YAW_UP: u32 = 0x4;
/// … a look-at that follows its character while current (statement 33).
const KEY_TRACK: u32 = 0x10;
/// … a look-at on a character, re-resolved every frame while next.
const KEY_CHARACTER: u32 = 0x40;
/// … resolved (24 / 26 / 32 bound to the captured pose, a target found).
const KEY_RESOLVED: u32 = 0x80;
/// The ease-out's exponent.
const EASE_OUT_POWER: f32 = 0.333;
/// The character's height share in a look-at: `z + agent_height · −0.75`.
const LOOK_HEIGHT_SHARE: f32 = -0.75;
/// The angle key with an angle (23), and the one naming the captured
/// angle (24).
const ANGLE_KEY: u8 = 23;
const ANGLE_CAPTURED: u8 = 24;
/// The FOV key (25), and the one naming the captured FOV (26).
const FOV_KEY: u8 = 25;
const FOV_CAPTURED: u8 = 26;
/// The look-at statements: a character (29), a position token (30), a
/// position token at a character's height (31), the captured look-at (32),
/// a followed character (33).
const LOOK_CHARACTER: u8 = 29;
const LOOK_POSITION: u8 = 30;
const LOOK_POSITION_AT_HEIGHT: u8 = 31;
const LOOK_CAPTURED: u8 = 32;
const LOOK_FOLLOW: u8 = 33;
/// The FOV track's bounds: outside `[30°, 180°]` the FOV is 75°.
const FOV_TRACK_MAX: f32 = std::f32::consts::PI;
/// Statement 34's seconds → the subtitle's ms (`seconds · 1000`).
const MS_PER_SECOND: u32 = 1000;
/// Statements 40 and 41, and the caption trigger: the subtitle's 10 000 ms.
pub const SPEAKER_SUBTITLE_MS: u32 = 10_000;
/// Statement 40's composed subtitle template.
pub const SPEAKER_SUBTITLE: u32 = 0x2f2;
/// The sound trigger the script registers for its caption: the token hash of `caption`.
pub const CAPTION_TRIGGER: u32 = 0x9f04_894d;
/// Statement 21's percent → the camera shake's magnitude (`pct · 0.32`).
const SHAKE_SCALE: f32 = 0.32;

/// The camera's orbit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Angle {
    /// Distance from the look-at.
    pub distance: f32,
    /// Yaw, radians.
    pub yaw: f32,
    /// Pitch, radians.
    pub pitch: f32,
    /// The key's wire flags byte (copied from the key reached or lerped toward;
    /// `0x6` the yaw's turn, `0x18` the ease).
    pub flags: u32,
}

/// The camera pose: angle, FOV and look-at point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// The orbit.
    pub angle: Angle,
    /// Radians.
    pub fov: f32,
    /// The look-at point, game units (−Z up).
    pub look_at: [f32; 3],
}

impl Pose {
    /// The orbit's eye about its look-at (with no height offset).
    #[must_use]
    pub fn eye(&self) -> [f32; 3] {
        let a = self.angle;
        let (sy, cy) = a.yaw.sin_cos();
        let (sp, cp) = a.pitch.sin_cos();
        let l = self.look_at;
        [
            l[0] + a.distance * cp * cy,
            l[1] + a.distance * cp * sy,
            l[2] - a.distance * sp,
        ]
    }

    /// The gameplay camera's `eye`, `target` and `fov` as an orbit (the inverse of
    /// [`Cinematic::camera`]).
    #[must_use]
    pub fn from_camera(eye: [f32; 3], target: [f32; 3], fov: f32) -> Self {
        let d = [eye[0] - target[0], eye[1] - target[1], eye[2] - target[2]];
        let distance = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let yaw = d[1].atan2(d[0]);
        // eye.z = look.z − d·sin(pitch).
        let pitch = if distance > 0.0 {
            (-d[2] / distance).clamp(-1.0, 1.0).asin()
        } else {
            0.0
        };
        Self {
            angle: Angle {
                distance,
                yaw,
                pitch,
                flags: 0,
            },
            fov,
            look_at: target,
        }
    }
}

/// What resolving a look-at asks of the world (the composition root's probes).
pub struct LookWorld<'a> {
    /// Where agent `id` stands (game world, −Z up); `None` for an agent that is not there.
    pub agent: &'a dyn Fn(u16) -> Option<[f32; 3]>,
    /// The agent's height; `None` reads as 0 (no model).
    pub height: &'a dyn Fn(u16) -> Option<f32>,
    /// The terrain's altitude at `(x, y)` for a statement-9 token.
    pub terrain: &'a dyn Fn([f32; 2]) -> Option<f32>,
}

impl std::fmt::Debug for LookWorld<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LookWorld").finish_non_exhaustive()
    }
}

/// A look-at key's operands and its point (filled when it is resolved).
#[derive(Clone, Copy, Debug, PartialEq)]
struct LookAt {
    /// Field `a`: the character (29, 33) or position (30, 31) token.
    target: u8,
    /// Field `c`: statement 31's character token.
    character: u8,
    point: [f32; 3],
}

/// One keyed track entry (the angle, FOV and look-at events).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Key<T> {
    time: f32,
    /// The statement (24 / 26 become 23 / 25 once resolved).
    statement: u8,
    /// The derived flags ([`KEY_LERP`], …).
    flags: u32,
    value: T,
}

/// One generic event: a command at a time (the thread loop may override its
/// count).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Event {
    time: f32,
    command: usize,
    count: Option<u8>,
}

/// What a generic event asks the composition root to show.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Statement 10: the overlay fades back to clear.
    FadeBack {
        /// Seconds.
        seconds: f32,
    },
    /// Statements 11 and 12: a fade (assumed: the cinematic effects' fade out); `colour`
    /// `None` = 11's default.
    Fade {
        /// Seconds.
        seconds: f32,
        /// Statement 12's palette index.
        colour: Option<u8>,
    },
    /// Statement 21: the camera shake (as `StoC 69` does).
    CameraShake {
        /// `m`: `pct · 0.32`.
        magnitude: f32,
        /// `s`.
        seconds: f32,
    },
    /// Statement 22: the shaky cam (`walk::camera::shake::Shake::start_shaky`).
    ShakyCam {
        /// The first byte, as a float.
        a: u8,
        /// `pct / 100`.
        value: f32,
        /// Seconds.
        seconds: f32,
    },
    /// Statement 34: a subtitle.
    Subtitle {
        /// The script's string (assumed encoded).
        text: Vec<u16>,
        /// How long, ms.
        ms: u32,
    },
    /// Statements 40/41 of a labelled token (an unlabelled one does nothing): the speaker's
    /// subtitle, 10 000 ms; 41 also replaces the caption with template `0x2f2` of the name and
    /// the caption.
    SpeakerSubtitle {
        /// The character token.
        token: u32,
        /// The composed subtitle, terminated; empty when it does not
        /// validate.
        text: Vec<u16>,
        /// 41: the composed caption, terminated (empty when it does not
        /// validate); `None` for 40.
        caption: Option<Vec<u16>>,
    },
    /// Statements 50-53 of a labelled token: the agent plays an animation; an unlabelled token
    /// does nothing.
    CharacterSequence {
        /// The token's agent (`258`).
        agent: u16,
        /// The animation id.
        anim: u32,
        /// 51 / 53.
        looped: bool,
        /// 52 / 53's offset; 0 for 50 / 51.
        offset: u32,
    },
    /// Statement 54 of a labelled token: the animation stops.
    CharacterSequenceStop {
        /// The token's agent.
        agent: u16,
    },
    /// Statement 76: the cinematic banner (`qol::game_label::cinematic_banner`).
    Banner {
        /// The two strings.
        texts: [Vec<u16>; 2],
        /// The third field.
        value: u16,
    },
    /// Statements 14–19: a sound. Nothing for file 0; the flags `type | 0x2000`, plus `0x10000`
    /// when a character token is given and `type & 3 == 0`; the volume scaled below 100;
    /// positioned at the character or the position token when one is given and found
    /// ([`Cinematic::sound_position`]). 19 then starts the speaker's lip sync (model deformer
    /// `0x339ec012`: [`Effect::Sound::speaker`]).
    Sound {
        /// The statement.
        statement: u8,
        /// The `.dat` file.
        file: u32,
        /// The sound type (14, 15, 17: 1; 16: 3; 18, 19: 4).
        ty: u32,
        /// The volume, percent (assumed from its use).
        volume: u8,
        /// 15 / 19: the character token.
        character: Option<u32>,
        /// 17: the position token.
        position: Option<u32>,
        /// 19's speaker, the character token's agent (no lip sync for an unlabelled token).
        speaker: Option<u16>,
    },
    /// Statements 55-58 on the token's agent (an unlabelled token does nothing): 55 and 58 add
    /// the model deformer `id`, 56 removes it, 57 sets its offset to `pct / 100`
    /// (`agent_model::deformer`).
    Deformer {
        /// The token's agent.
        agent: u16,
        /// The deformer sequence id.
        id: u32,
        /// What to do.
        op: crate::casting::DeformerOp,
    },
    /// Statement 13: a sound type `{0, 1, 3, 4}[category]` ducked to `pct / 100` over `ms`; all
    /// five types return to 1.0 over 250 ms when the cinematic ends.
    Duck {
        /// The sound type.
        ty: u32,
        /// The scale.
        scale: f32,
        /// The ramp, ms.
        ms: u32,
    },
    /// Statement 37: the agent fades to `pct / 100` over `ms` ([`fade`]).
    CharacterFade {
        /// The token's agent.
        agent: u16,
        /// `pct / 100`.
        target: f32,
        /// The ramp, ms.
        ms: u32,
    },
    /// Statement 44: the weapons hidden or shown.
    WeaponsHide {
        /// The token's agent.
        agent: u16,
        /// `b != 0`.
        hide: bool,
    },
    /// Statements 82–86, the post-process override: 82 `Apply(ms / 1000)`, 83 `Bloom(pct
    /// / 100)`, 84 `MotionBlur(a / 100, b / 100)`, 85 `Revert(ms / 1000)`, 86 `Tint(a /
    /// 100, palette[c], b / 100)`.
    PostOverride(crate::post_override::PostOverrideCall),
    /// Statement 20: the environment tag `a` takes tag `b`'s environment
    /// (`EnvironmentChunk::env_fade`; the seconds are never read).
    EnvFade {
        /// The tag whose environment is replaced (none: the defaults).
        a: u16,
        /// The tag whose environment it takes.
        b: u16,
        /// The authored seconds (unused by the client).
        seconds: f32,
    },
    /// A statement Eden reads and does not play yet: **Pending**. 89 enables terrain updates.
    Pending {
        /// The statement.
        statement: u8,
    },
}

/// A live cinematic.
#[derive(Clone, Debug)]
pub struct Cinematic {
    script: Script,
    clock: f32,
    flags: u32,
    generic: VecDeque<Event>,
    /// The three tracks; the head is the cursor, and passed keys are freed.
    angles: VecDeque<Key<Angle>>,
    fovs: VecDeque<Key<f32>>,
    looks: VecDeque<Key<LookAt>>,
    current: Pose,
    captured: Pose,
    height_offset: f32,
    characters: BTreeMap<u32, (u16, Vec<u16>)>,
}

impl Cinematic {
    /// A script built from `260`'s bytes; `gameplay` is the camera at the time.
    #[must_use]
    pub fn new(script: Script, gameplay: Pose) -> Self {
        Self {
            script,
            clock: 0.0,
            flags: 0,
            generic: VecDeque::new(),
            angles: VecDeque::new(),
            fovs: VecDeque::new(),
            looks: VecDeque::new(),
            current: gameplay,
            captured: gameplay,
            height_offset: 0.0,
            characters: BTreeMap::new(),
        }
    }

    /// The decoded script.
    #[must_use]
    pub const fn script(&self) -> &Script {
        &self.script
    }

    /// The script's clock, seconds.
    #[must_use]
    pub const fn clock(&self) -> f32 {
        self.clock
    }

    /// The flags word.
    #[must_use]
    pub const fn flags(&self) -> u32 {
        self.flags
    }

    /// The start (`259 Play`): `flags |= 8`, the camera captured, the
    /// current and the captured FOV 75°.
    pub fn start(&mut self, gameplay: Pose) {
        self.flags |= FLAG_STARTED;
        self.capture(gameplay);
    }

    /// The gameplay camera into the captured pose, both FOVs 75°, the current pose the
    /// captured one.
    fn capture(&mut self, gameplay: Pose) {
        self.captured = Pose {
            fov: START_FOV,
            ..gameplay
        };
        self.current = self.captured;
    }

    /// `258 LabelCharacter`.
    pub fn label(&mut self, token: u32, agent: u16, name: Vec<u16>) {
        self.characters.insert(token, (agent, name));
    }

    /// The agent a character token is bound to.
    #[must_use]
    pub fn agent_of(&self, token: u32) -> Option<u16> {
        self.characters.get(&token).map(|c| c.0)
    }

    /// Activates chain `n`: a chain past the table is ignored; `n == 1` resets the clock,
    /// re-captures and sets FOV 75°; every `n ≥ 1` holds the current pose from now.
    pub fn activate_chain(&mut self, n: u8, gameplay: Pose) {
        let Some(&(start, count)) = self.script.chains.get(usize::from(n)) else {
            return;
        };
        if n == 1 {
            self.clock = 0.0;
            self.capture(gameplay);
            self.flags |= FLAG_CHAIN1;
        }
        if n >= 1 {
            // The hold keys: 23 (flags 0, a cut), 25 (0), 30 resolved.
            let time = self.clock;
            self.angles.push_back(Key {
                time,
                statement: ANGLE_KEY,
                flags: 0,
                value: self.current.angle,
            });
            self.fovs.push_back(Key {
                time,
                statement: FOV_KEY,
                flags: 0,
                value: self.current.fov,
            });
            self.looks.push_back(Key {
                time,
                statement: LOOK_POSITION,
                flags: KEY_RESOLVED,
                value: LookAt {
                    target: 0,
                    character: 0,
                    point: self.current.look_at,
                },
            });
        }
        let end = start.saturating_add(count);
        for index in start..end {
            let Some(cmd) = self.script.commands.get(index) else {
                break;
            };
            let at = self.clock + cmd.time;
            self.schedule(index, at);
        }
    }

    /// Inserts command `index` at `at` into its track or the generic list.
    fn schedule(&mut self, index: usize, at: f32) {
        let Some(cmd) = self.script.commands.get(index) else {
            return;
        };
        let statement = cmd.statement;
        match statement {
            // 23 {a distance, b yaw, c pitch, d flags}; 24 {d flags}: the
            // captured angle, bound when the key is resolved.
            ANGLE_KEY | ANGLE_CAPTURED => {
                let (value, raw) = if statement == ANGLE_KEY {
                    let raw = flags_of(cmd.int(3));
                    #[allow(clippy::cast_precision_loss, reason = "a u16 distance")]
                    let distance = cmd.int(0) as f32;
                    let angle = Angle {
                        distance,
                        yaw: degrees(cmd.int(1)),
                        pitch: degrees(cmd.int(2)),
                        flags: raw,
                    };
                    (angle, raw)
                } else {
                    let raw = flags_of(cmd.int(0));
                    let angle = Angle {
                        distance: 0.0,
                        yaw: 0.0,
                        pitch: 0.0,
                        flags: raw,
                    };
                    (angle, raw)
                };
                self.angles.push_back(Key {
                    time: at,
                    statement,
                    flags: angle_key_flags(raw),
                    value,
                });
            }
            // 25 {a fov, b flags}; 26 {b flags}: the captured FOV.
            FOV_KEY | FOV_CAPTURED => {
                let (value, raw) = if statement == FOV_KEY {
                    (degrees(cmd.int(0)), flags_of(cmd.int(1)))
                } else {
                    (0.0, flags_of(cmd.int(0)))
                };
                self.fovs.push_back(Key {
                    time: at,
                    statement,
                    flags: lerp_key_flags(raw),
                    value,
                });
            }
            // 29 / 30 {a target, b flags}, 31 {a, b, c character}, 32 {b},
            // 33 {a}: fixed flags `0x50`.
            LOOK_CHARACTER..=LOOK_FOLLOW => {
                let byte = |i: usize| u8::try_from(cmd.int(i)).unwrap_or(0);
                let (target, raw, character) = match statement {
                    LOOK_CAPTURED => (0, flags_of(cmd.int(0)), 0),
                    LOOK_FOLLOW => (byte(0), 0, 0),
                    LOOK_POSITION_AT_HEIGHT => (byte(0), flags_of(cmd.int(1)), byte(2)),
                    _ => (byte(0), flags_of(cmd.int(1)), 0),
                };
                let flags = match statement {
                    LOOK_CHARACTER => KEY_CHARACTER | lerp_key_flags(raw),
                    LOOK_FOLLOW => KEY_TRACK | KEY_CHARACTER,
                    _ => lerp_key_flags(raw),
                };
                self.looks.push_back(Key {
                    time: at,
                    statement,
                    flags,
                    value: LookAt {
                        target,
                        character,
                        point: [0.0; 3],
                    },
                });
            }
            _ => self.generic.push_back(Event {
                time: at,
                command: index,
                count: None,
            }),
        }
    }

    /// `261 Terminate`: end once the generic events have played out.
    pub fn terminate(&mut self) {
        self.flags |= FLAG_ENDING;
    }

    /// `254 Abort`: `0x10`, every list cleared, the captured pose back.
    pub fn abort(&mut self) {
        self.flags |= FLAG_ENDING;
        self.generic.clear();
        self.angles.clear();
        self.fovs.clear();
        self.looks.clear();
        self.current = self.captured;
    }

    /// Ending and the generic list drained: the composition root tears it down.
    #[must_use]
    pub fn finished(&self) -> bool {
        self.flags & FLAG_ENDING != 0 && self.generic.is_empty()
    }

    /// One frame of `dt`: the clock, the angle and FOV tracks when their cursor's time is
    /// reached, then the events due, as effects. The look-at track needs the world:
    /// [`Self::advance_look_at`]. `height` is the agent's height for statement 27's agent.
    pub fn advance(&mut self, dt: f32, height: &dyn Fn(u16) -> Option<f32>) -> Vec<Effect> {
        self.clock += dt.max(0.0);
        let clock = self.clock;
        if self.angles.front().is_some_and(|k| clock >= k.time) {
            self.advance_angle();
        }
        if self.fovs.front().is_some_and(|k| clock >= k.time) {
            self.advance_fov();
        }
        let mut out = Vec::new();
        while let Some(&event) = self.generic.front() {
            if event.time > clock {
                break;
            }
            self.generic.pop_front();
            if let Some(effect) = self.process(event, height) {
                out.push(effect);
            }
        }
        out
    }

    /// The angle track: the cursor walks to the last key reached; that key resolved (24 → the
    /// captured angle); with no later key, or one without [`KEY_LERP`], the angle is the
    /// cursor's; else a lerp of distance, yaw and pitch at the eased fraction, the flags byte
    /// the next key's.
    fn advance_angle(&mut self) {
        let clock = self.clock;
        pass(&mut self.angles, clock);
        let captured = self.captured.angle;
        let keys = self.angles.make_contiguous();
        let Some(cur) = keys.first_mut() else {
            return;
        };
        if cur.flags & KEY_RESOLVED == 0 {
            bind_angle(cur, captured);
            cur.flags = KEY_RESOLVED;
        }
        match keys {
            [cur, next, ..] if next.flags & KEY_LERP != 0 => {
                if next.flags & KEY_RESOLVED == 0 {
                    resolve_angles(cur, next, captured);
                }
                let t = fraction(clock, cur.time, next.time, next.flags);
                let (a, b) = (cur.value, next.value);
                self.current.angle = Angle {
                    distance: lerp(a.distance, b.distance, t),
                    yaw: lerp(a.yaw, b.yaw, t),
                    pitch: lerp(a.pitch, b.pitch, t),
                    flags: b.flags,
                };
            }
            [cur, ..] => self.current.angle = cur.value,
            [] => {}
        }
    }

    /// The FOV track: as the angle track over one value (26 → the captured FOV, resolving keeps
    /// the flags); the result outside `[30°, 180°]` is 75°.
    fn advance_fov(&mut self) {
        let clock = self.clock;
        pass(&mut self.fovs, clock);
        let captured = self.captured.fov;
        let keys = self.fovs.make_contiguous();
        let fov = match keys {
            [cur, next, ..] if next.flags & KEY_LERP != 0 => {
                bind_fov(cur, captured);
                bind_fov(next, captured);
                let t = fraction(clock, cur.time, next.time, next.flags);
                lerp(cur.value, next.value, t)
            }
            [cur, ..] => {
                bind_fov(cur, captured);
                cur.value
            }
            [] => return,
        };
        self.current.fov = if fov < FOV_RANGE.0 || fov > FOV_TRACK_MAX {
            START_FOV
        } else {
            fov
        };
    }

    /// The look-at track, when the cursor's time is reached: each key the
    /// cursor walks onto is resolved (once) and is the look-at; the cursor is
    /// re-resolved while it follows (`KEY_TRACK` + `KEY_CHARACTER`, statement
    /// 33); with no later key the look-at is the cursor's and
    /// [`FLAG_LOOK_LERP`] clears. A next key with `KEY_LERP` (and a cursor that
    /// does not follow) is resolved unless it is a resolved non-character key,
    /// and lerped toward; [`FLAG_LOOK_LERP`] is set while the next key has
    /// `KEY_LERP`.
    pub fn advance_look_at(&mut self, world: &LookWorld<'_>) {
        const FOLLOW: u32 = KEY_TRACK | KEY_CHARACTER;
        let clock = self.clock;
        if !self.looks.front().is_some_and(|k| clock >= k.time) {
            return;
        }
        while self.looks.get(1).is_some_and(|k| k.time <= clock) {
            self.looks.pop_front();
            let point = self.resolved_look_at(0, world, |flags| flags & KEY_RESOLVED == 0);
            if let Some(point) = point {
                self.current.look_at = point;
            }
        }
        let cur = self.resolved_look_at(0, world, |flags| {
            flags & KEY_RESOLVED == 0 || flags & FOLLOW == FOLLOW
        });
        let (Some(cur_point), Some(cur)) = (cur, self.looks.front().copied()) else {
            return;
        };
        let Some(next) = self.looks.get(1).copied() else {
            self.current.look_at = cur_point;
            self.flags &= !FLAG_LOOK_LERP;
            return;
        };
        if cur.flags & KEY_TRACK == 0 && next.flags & KEY_LERP != 0 {
            let b = self
                .resolved_look_at(1, world, |flags| {
                    flags & (KEY_CHARACTER | KEY_RESOLVED) != KEY_RESOLVED
                })
                .unwrap_or(next.value.point);
            let t = fraction(clock, cur.time, next.time, next.flags);
            let a = cur_point;
            self.current.look_at = [
                lerp(a[0], b[0], t),
                lerp(a[1], b[1], t),
                lerp(a[2], b[2], t),
            ];
        } else {
            self.current.look_at = cur_point;
        }
        if next.flags & KEY_LERP != 0 {
            self.flags |= FLAG_LOOK_LERP;
        } else {
            self.flags &= !FLAG_LOOK_LERP;
        }
    }

    /// Look-at key `i`, resolved first when `when(flags)` holds; its point.
    fn resolved_look_at(
        &mut self,
        i: usize,
        world: &LookWorld<'_>,
        when: impl Fn(u32) -> bool,
    ) -> Option<[f32; 3]> {
        let mut key = self.looks.get(i).copied()?;
        if when(key.flags) {
            self.resolve_look_at(&mut key, world);
            if let Some(slot) = self.looks.get_mut(i) {
                *slot = key;
            }
        }
        Some(key.value.point)
    }

    /// Resolves a look-at: the point starts as the current look-at; 29 / 33 a
    /// labelled, present character at `z + height · −0.75`; 30 a position
    /// token; 31 a position token, lowered by a labelled, present
    /// character's height; 32 the captured look-at. Resolved only when its
    /// target was found (a missing one is retried on the next frame).
    fn resolve_look_at(&self, key: &mut Key<LookAt>, world: &LookWorld<'_>) {
        let agent = |token: u8| {
            let agent = self.agent_of(u32::from(token))?;
            Some((agent, (world.agent)(agent)?))
        };
        let height = |agent: u16| (world.height)(agent).unwrap_or(0.0);
        key.value.point = self.current.look_at;
        let point = match key.statement {
            LOOK_CHARACTER | LOOK_FOLLOW => agent(key.value.target)
                .map(|(id, [x, y, z])| [x, y, z + height(id) * LOOK_HEIGHT_SHARE]),
            LOOK_POSITION => self.position_point(key.value.target, world),
            LOOK_POSITION_AT_HEIGHT => {
                let Some(p) = self.position_point(key.value.target, world) else {
                    return;
                };
                key.value.point = p;
                agent(key.value.character).map(|(id, _)| [p[0], p[1], p[2] - height(id)])
            }
            LOOK_CAPTURED => Some(self.captured.look_at),
            _ => None,
        };
        if let Some(point) = point {
            key.value.point = point;
            key.flags |= KEY_RESOLVED;
        }
    }

    /// A position token's point: statement 8's own `z`, statement 9's the
    /// terrain's (**Eden**: the current look-at's `z` where the terrain has no
    /// answer).
    #[allow(clippy::cast_precision_loss, reason = "world units")]
    fn position_point(&self, key: u8, world: &LookWorld<'_>) -> Option<[f32; 3]> {
        let p = self.script.position(key)?;
        let xy = [p.xy[0] as f32, p.xy[1] as f32];
        let z = p.z.map_or_else(
            || (world.terrain)(xy).unwrap_or(self.current.look_at[2]),
            |z| z as f32,
        );
        Some([xy[0], xy[1], z])
    }

    /// A sound's position: a character token (15, 19) puts the sound at its labelled agent when
    /// the agent is there (taken once at the play), and a position token (17) puts it at the
    /// token. Anything else, or a token that is not found, plays unpositioned. A character
    /// token never falls back to the position.
    #[must_use]
    pub fn sound_position(
        &self,
        character: Option<u32>,
        position: Option<u32>,
        world: &LookWorld<'_>,
    ) -> Option<[f32; 3]> {
        if let Some(token) = character {
            return self.agent_of(token).and_then(|agent| (world.agent)(agent));
        }
        let key = u8::try_from(position?).ok()?;
        self.position_point(key, world)
    }

    /// The agents `258` bound to character tokens.
    pub fn labelled_agents(&self) -> impl Iterator<Item = u16> + '_ {
        self.characters.values().map(|c| c.0)
    }

    /// `flags & 2`: the look-at lerps. The view then eases through its smoothed points, else it
    /// is set ([`view::OverrideView::advance`]).
    #[must_use]
    pub const fn look_lerps(&self) -> bool {
        self.flags & FLAG_LOOK_LERP != 0
    }

    /// [`Self::process`]'s sounds (statements 14-19): a lead token for 15 /
    /// 17 / 19 (character, position, speaker), then the file and volume.
    fn sound_effect(&self, cmd: &Command) -> Effect {
        let lead = matches!(cmd.statement, 15 | 17 | 19);
        let at = usize::from(lead);
        let token = lead.then(|| field_ms(cmd.int(0)));
        Effect::Sound {
            statement: cmd.statement,
            file: field_ms(cmd.int(at)),
            ty: match cmd.statement {
                16 => 3,
                18 | 19 => 4,
                _ => 1,
            },
            volume: field_byte(cmd.int(at.saturating_add(1))),
            character: token.filter(|_| matches!(cmd.statement, 15 | 19)),
            position: token.filter(|_| cmd.statement == 17),
            speaker: token
                .filter(|_| cmd.statement == 19)
                .and_then(|t| self.characters.get(&t))
                .map(|c| c.0),
        }
    }

    /// [`Self::process`]'s character statements (37, 44, 50-58) on a token's
    /// labelled agent; `None` for an unlabelled token.
    fn character_effect(&self, cmd: &Command) -> Option<Effect> {
        let ms = field_ms;
        Some(match cmd.statement {
            50..=53 => Effect::CharacterSequence {
                agent: self.characters.get(&ms(cmd.int(0)))?.0,
                anim: ms(cmd.int(1)),
                looped: matches!(cmd.statement, 51 | 53),
                offset: if cmd.statement >= 52 {
                    ms(cmd.int(2))
                } else {
                    0
                },
            },
            54 => Effect::CharacterSequenceStop {
                agent: self.characters.get(&ms(cmd.int(0)))?.0,
            },
            // The deformers (the token's character or nothing).
            55..=58 => {
                use crate::agent_model::deformer::{
                    CHAR_DEFORMER_FROZEN, CHAR_DEFORMER_RUNS, CHAR_DEFORMER_WEIGHT,
                };
                use crate::casting::DeformerOp;
                let agent = self.characters.get(&ms(cmd.int(0)))?.0;
                let op = match cmd.statement {
                    55 => DeformerOp::Add {
                        weight: CHAR_DEFORMER_WEIGHT,
                        flags: CHAR_DEFORMER_FROZEN,
                    },
                    58 => DeformerOp::Add {
                        weight: CHAR_DEFORMER_WEIGHT,
                        flags: CHAR_DEFORMER_RUNS,
                    },
                    56 => DeformerOp::Remove,
                    _ => {
                        #[allow(clippy::cast_precision_loss, reason = "a percent")]
                        let f = ms(cmd.int(2)) as f32 / 100.0;
                        DeformerOp::Offset(f)
                    }
                };
                Effect::Deformer {
                    agent,
                    id: ms(cmd.int(1)),
                    op,
                }
            }
            // 37 the fade and 44 the weapons hidden, on the token's agent (an unlabelled token
            // does nothing).
            37 => {
                #[allow(clippy::cast_precision_loss, reason = "a percent")]
                let target = cmd.int(1) as f32 / 100.0;
                Effect::CharacterFade {
                    agent: self.characters.get(&ms(cmd.int(0)))?.0,
                    target,
                    ms: ms(cmd.int(2)),
                }
            }
            44 => Effect::WeaponsHide {
                agent: self.characters.get(&ms(cmd.int(0)))?.0,
                hide: cmd.int(1) != 0,
            },
            _ => return None,
        })
    }

    /// What one due event does.
    fn process(&mut self, event: Event, height: &dyn Fn(u16) -> Option<f32>) -> Option<Effect> {
        let cmd = self.script.commands.get(event.command)?.clone();
        let (secs, byte, ms) = (field_secs, field_byte, field_ms);
        Some(match cmd.statement {
            1 => return None,
            10 => Effect::FadeBack {
                seconds: secs(cmd.int(0)),
            },
            11 => Effect::Fade {
                seconds: secs(cmd.int(0)),
                colour: None,
            },
            12 => Effect::Fade {
                seconds: secs(cmd.int(0)),
                colour: Some(byte(cmd.int(1))),
            },
            13 => {
                self.flags |= FLAG_DUCKED;
                let category = usize::from(byte(cmd.int(0)));
                #[allow(clippy::cast_precision_loss, reason = "a percent")]
                let scale = cmd.int(1).clamp(0, 100) as f32 / 100.0;
                match DUCK_TYPES.get(category) {
                    Some(&ty) => Effect::Duck {
                        ty,
                        scale,
                        ms: ms(cmd.int(2)),
                    },
                    None => return None,
                }
            }
            14..=19 => self.sound_effect(&cmd),
            21 => {
                #[allow(clippy::cast_precision_loss, reason = "a percent")]
                let magnitude = cmd.int(0) as f32 * SHAKE_SCALE;
                Effect::CameraShake {
                    magnitude,
                    seconds: secs(cmd.int(1)),
                }
            }
            22 => {
                #[allow(clippy::cast_precision_loss, reason = "a percent")]
                let value = cmd.int(1) as f32 / 100.0;
                Effect::ShakyCam {
                    a: byte(cmd.int(0)),
                    value,
                    seconds: secs(cmd.int(2)),
                }
            }
            27 => {
                let token = ms(cmd.int(0));
                if let Some(h) = self.agent_of(token).and_then(height) {
                    self.height_offset = h - HEIGHT_DROP;
                }
                return None;
            }
            28 => {
                self.height_offset = 0.0;
                return None;
            }
            34 => Effect::Subtitle {
                text: cmd.str(0).to_vec(),
                ms: ms(cmd.int(1)).saturating_mul(MS_PER_SECOND),
            },
            40 | 41 => {
                // The token's character or nothing.
                let token = ms(cmd.int(0));
                let name = &self.characters.get(&token)?.1;
                Effect::SpeakerSubtitle {
                    token,
                    text: speaker_line(name, cmd.str(1)),
                    caption: (cmd.statement == 41).then(|| speaker_line(name, cmd.str(2))),
                }
            }
            37 | 44 | 50..=58 => return self.character_effect(&cmd),
            76 => Effect::Banner {
                texts: [cmd.str(0).to_vec(), cmd.str(1).to_vec()],
                value: u16::try_from(cmd.int(2)).unwrap_or(0),
            },
            90 => {
                let count = event.count.unwrap_or_else(|| byte(cmd.int(0)));
                if count != 0 {
                    self.thread_loop(&cmd, event, count);
                }
                return None;
            }
            20 => Effect::EnvFade {
                a: u16::try_from(cmd.int(0)).unwrap_or(0),
                b: u16::try_from(cmd.int(1)).unwrap_or(0),
                seconds: secs(cmd.int(2)),
            },
            82..=86 => post_override_effect(&cmd),
            s => Effect::Pending { statement: s },
        })
    }

    /// The thread loop: the thread's loopable commands re-inserted sorted at
    /// `event.time + command.time`, and the loop itself with `count − 1`.
    fn thread_loop(&mut self, looper: &Command, event: Event, count: u8) {
        let thread = looper.thread;
        let again: Vec<(usize, f32)> = self
            .script
            .commands
            .iter()
            .enumerate()
            .filter(|(_, c)| c.thread == thread && LOOPABLE.contains(&c.statement))
            .map(|(i, c)| (i, event.time + c.time))
            .collect();
        for (command, time) in again {
            self.insert_sorted(Event {
                time,
                command,
                count: None,
            });
        }
        self.insert_sorted(Event {
            time: event.time + looper.time,
            command: event.command,
            count: Some(count.saturating_sub(1)),
        });
    }

    /// A thread loop whose own time is not ahead of the clock runs all its
    /// passes in one advance; past [`MAX_GENERIC_EVENTS`] it stops
    /// re-inserting, so a script cannot queue events without end.
    fn insert_sorted(&mut self, event: Event) {
        if self.generic.len() >= MAX_GENERIC_EVENTS {
            return;
        }
        let at = self.generic.partition_point(|e| e.time <= event.time);
        self.generic.insert(at, event);
    }

    /// `(eye, look_at, fov)` from the current pose (the look-at as [`Self::advance_look_at`]
    /// last left it).
    #[must_use]
    pub fn camera(&self) -> ([f32; 3], [f32; 3], f32) {
        let look = self.current.look_at;
        let mut eye = self.current.eye();
        eye[2] -= self.height_offset;
        let fov = if (FOV_RANGE.0..=FOV_RANGE.1).contains(&self.current.fov) {
            self.current.fov
        } else {
            START_FOV
        };
        (eye, look, fov)
    }
}

/// Integer degrees → radians in `[−π, π]`.
#[allow(clippy::cast_precision_loss, reason = "a small degree count")]
fn degrees(v: i64) -> f32 {
    wrap_yaw((v as f32).to_radians())
}

fn flags_of(v: i64) -> u32 {
    u32::try_from(v).unwrap_or(0)
}

/// The ease bits from a wire flags byte: `0x18` = 8 → [`KEY_EASE_IN`], `0x10` / `0x18` →
/// [`KEY_EASE_OUT`], 0 → none.
const fn ease_bits(raw: u32) -> u32 {
    match raw & 0x18 {
        0 => 0,
        8 => KEY_EASE_IN,
        _ => KEY_EASE_OUT,
    }
}

/// A FOV or look-at (30–32) key's flags: 0 for a zero byte (a cut), else
/// [`KEY_LERP`] and the ease (29 adds [`KEY_CHARACTER`]).
const fn lerp_key_flags(raw: u32) -> u32 {
    if raw == 0 {
        0
    } else {
        KEY_LERP | ease_bits(raw)
    }
}

/// An angle key's flags: as [`lerp_key_flags`], and the yaw's turn from
/// bits `0x6` (0 the shortest, 2 down, 4 / 6 up).
const fn angle_key_flags(raw: u32) -> u32 {
    if raw == 0 {
        return 0;
    }
    let turn = match raw & 6 {
        0 => 0,
        2 => KEY_YAW_DOWN,
        _ => KEY_YAW_UP,
    };
    KEY_LERP | turn | ease_bits(raw)
}

/// The cursor walk: frees each head whose successor's time is reached.
fn pass<T>(track: &mut VecDeque<Key<T>>, clock: f32) {
    while track.get(1).is_some_and(|k| k.time <= clock) {
        track.pop_front();
    }
}

/// `t = (clock − from) / (to − from)` (1 for equal times), eased by the
/// next key's flags: [`KEY_EASE_IN`] `t³`, [`KEY_EASE_OUT`] `t^0.333`.
#[allow(clippy::float_cmp, reason = "the client's own test")]
fn fraction(clock: f32, from: f32, to: f32, flags: u32) -> f32 {
    if to == from {
        return 1.0;
    }
    let t = (clock - from) / (to - from);
    if flags & KEY_EASE_IN != 0 {
        t * (t * t)
    } else if flags & KEY_EASE_OUT != 0 {
        t.powf(EASE_OUT_POWER)
    } else {
        t
    }
}

/// Statement 24 → 23 with the captured angle.
fn bind_angle(key: &mut Key<Angle>, captured: Angle) {
    if key.statement == ANGLE_CAPTURED {
        key.statement = ANGLE_KEY;
        key.value = captured;
    }
}

/// Statement 26 → the captured FOV, once (the flags kept).
fn bind_fov(key: &mut Key<f32>, captured: f32) {
    if key.flags & KEY_RESOLVED == 0 {
        if key.statement == FOV_CAPTURED {
            key.value = captured;
        }
        key.flags |= KEY_RESOLVED;
    }
}

/// `fmodf(yaw, 2π)` brought into `[−π, π]`.
fn wrap_yaw(yaw: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    let r = yaw % TAU;
    if r > PI {
        r - TAU
    } else if r < -PI {
        r + TAU
    } else {
        r
    }
}

/// Resolves a lerp's two angle keys: both bound (24 → the captured angle), both yaws wrapped; a
/// next key without a turn takes the shorter one; the next yaw moved by 2π so the lerp turns
/// that way (up: never below the current's; down: never above); both resolved.
fn resolve_angles(cur: &mut Key<Angle>, next: &mut Key<Angle>, captured: Angle) {
    use std::f32::consts::{PI, TAU};
    bind_angle(cur, captured);
    bind_angle(next, captured);
    cur.value.yaw = wrap_yaw(cur.value.yaw);
    let (c, n) = (cur.value.yaw, wrap_yaw(next.value.yaw));
    next.value.yaw = n;
    if next.flags & (KEY_YAW_DOWN | KEY_YAW_UP) == 0 {
        next.flags |= if c > n {
            if c - n > PI { KEY_YAW_UP } else { KEY_YAW_DOWN }
        } else if n - c > PI {
            KEY_YAW_DOWN
        } else {
            KEY_YAW_UP
        };
    }
    if next.flags & KEY_YAW_UP != 0 {
        if n < c {
            next.value.yaw = n + TAU;
        }
    } else if n > c {
        next.value.yaw = n - TAU;
    }
    cur.flags |= KEY_RESOLVED;
    next.flags |= KEY_RESOLVED;
}

/// A command's ms field as seconds.
fn field_secs(v: i64) -> f32 {
    #[allow(clippy::cast_precision_loss, reason = "a ms field")]
    let s = v as f32 / 1000.0;
    s
}

/// A command's byte field (0 when out of range).
fn field_byte(v: i64) -> u8 {
    u8::try_from(v).unwrap_or(0)
}

/// A command's u32 field (0 when out of range).
fn field_ms(v: i64) -> u32 {
    u32::try_from(v).unwrap_or(0)
}

/// [`Cinematic::process`]'s post-override statements (82-86).
fn post_override_effect(cmd: &Command) -> Effect {
    use crate::post_override::{PostOverrideCall, palette_colour};
    let (secs, byte) = (field_secs, field_byte);
    #[allow(clippy::cast_precision_loss, reason = "a percent byte")]
    let pct = |i: usize| cmd.int(i) as f32 / 100.0;
    Effect::PostOverride(match cmd.statement {
        82 => PostOverrideCall::Apply {
            seconds: secs(cmd.int(0)),
        },
        83 => PostOverrideCall::Bloom { amount: pct(0) },
        84 => PostOverrideCall::MotionBlur {
            amount: pct(0),
            zoom: pct(1),
        },
        85 => PostOverrideCall::Revert {
            seconds: secs(cmd.int(0)),
        },
        _ => PostOverrideCall::Tint {
            a: pct(0),
            colour: palette_colour(byte(cmd.int(2))),
            b: pct(1),
        },
    })
}

#[cfg(test)]
mod tests;
