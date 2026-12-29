//! Keyboard movement: the client's per-frame walk controller
//! for the keys, turning the held keys into the local
//! player's directional moves and stops on a [`World`].
//!
//! Each frame ([`Walker::advance`]):
//!
//! 1. The keys become three signs: `forward` (forward or autorun, minus
//!    back), `strafe` (right minus left) and `turn` (left minus right). With
//!    no forward/back and no (or both) strafe keys, a player whose drawn copy
//!    still moves does not turn (its velocity is non-zero).
//! 2. On the first moving frame the desired direction takes the camera's
//!    (the camera vector), when the caller has one.
//! 3. Turning rotates the desired direction by `elapsed · turn · 2π/3` —
//!    slowed to ×0.425 / ×0.565 / ×0.752 for the first 0.5 / 0.75 / 1 s of
//!    turning while moving.
//! 4. The walk vector: `forward · dir` plus the strafe perpendicular
//!    `strafe · (dir.y, −dir.x)`, forward-diagonals weighted 2:1, normalised.
//! 5. **What is sent**: a
//!    target [`WALK_REACH`] units ahead, a directional move order with a
//!    send (`CtoS 61`) when the keys change, when turning starts or stops,
//!    when the player is within 256 units of the last target sent, and when
//!    the walk turned away from it (by `0.268` after 250 ms, `0.0003` after
//!    500 ms). Between sends, a turning walk is re-predicted locally every
//!    50 ms without a send. Releasing every movement key stops:
//!    the stop order (`CtoS 71`). A target equal to the last one
//!    sent is never re-sent.
//! 6. **Turning in place**: wherever the walk's turn changes from the one
//!    last ordered, the rotate order `(turn)` runs
//!    ([`World::order_rotate`]): a standing drawn copy spins at `|turn| ·
//!    2π/3` rad/s (and its view eases after it, playing the turn-in-place
//!    states), `CtoS 64` is sent while it stands; turn `0` stops the spin.
//!
//! 7. **The click-hold steering**: the left
//!    button alone, held since a press on the game view, walks toward the
//!    ground under the pointer; its release (or a look button) stops. The
//!    walk's sends and the click's dedup share one last target
//!    ([`LastWalk`]).
//!
//! # What is not here
//!
//! The mouse walk's camera modes, the press's own
//! zero-time advance, a mouse move's late press stamp (a left press during a look,
//! then a move), the gamepad, the camera's own modes (autorun's double-tap timer is in
//! `keybinds::walk_input`), the reverse key (`0xb1`), the busy gate on a standing turn
//! (Eden has no busy state; a standing player always turns). The 250 ms
//! face-desired-direction timer is the world's (`World::face_timer`), armed here from
//! the look's desired direction.
//!
//! **Precision:** `f32` per operation; `atan2`/`cos`/`sin` and the normalise
//! are the world model's (the same client routines). The rotate: one exact
//! `f32` compare (only equal skips, NaN is "changed"), as Rust's `==`.

pub mod camera;

use crate::world::agent::{atan2, cos_sin, normalised};
use crate::world::control::{OrderMoveDir, OrderRotate, OrderStop, ROTATE_RATE};
use crate::world::{MovePaths, World, WorldError};

/// How far ahead the walk aims, world units (`768.0f`).
pub const WALK_REACH: f32 = 768.0;

/// Within this squared distance of the last target sent, the next frame
/// re-sends (`65536.0f`: 256 units).
pub const RESEND_NEAR_SQ: f32 = 65_536.0;

/// The turn rate, radians per second (`2.0943952f` widened):
/// the same constant the drawn copy spins at.
pub const TURN_RATE: f32 = ROTATE_RATE;

/// The turn-while-moving ramp: until [`RAMP_FIRST_S`] seconds of turning the
/// rate is × [`RAMP_FIRST`], until [`RAMP_SECOND_S`] × [`RAMP_SECOND`],
/// until [`RAMP_THIRD_S`] × [`RAMP_THIRD`].
pub const RAMP_FIRST_S: f32 = 0.5;
/// See [`RAMP_FIRST_S`].
pub const RAMP_FIRST: f32 = 0.425;
/// See [`RAMP_FIRST_S`].
pub const RAMP_SECOND_S: f32 = 0.75;
/// See [`RAMP_FIRST_S`].
pub const RAMP_SECOND: f32 = 0.565;
/// See [`RAMP_FIRST_S`].
pub const RAMP_THIRD_S: f32 = 1.0;
/// See [`RAMP_FIRST_S`].
pub const RAMP_THIRD: f32 = 0.752;

/// Before this many ms since the last send the walk is not re-aimed at all;
/// before [`AIM_LATE_MS`] it is re-aimed past [`AIM_SOON_SQ`].
pub const AIM_HOLD_MS: u32 = 250;
/// See [`AIM_HOLD_MS`].
pub const AIM_LATE_MS: u32 = 500;
/// The squared turn away from the last target that re-sends between
/// [`AIM_HOLD_MS`] and [`AIM_LATE_MS`] (`0.268f`).
pub const AIM_SOON_SQ: f32 = 0.268;
/// The squared turn that re-sends after [`AIM_LATE_MS`], and re-predicts
/// locally (`0.0003f`).
pub const AIM_LATE_SQ: f32 = 0.000_3;
/// A local re-prediction waits more than this many ms since the last send.
pub const REPREDICT_AFTER_MS: u32 = 49;

/// The left button went down on the game view (also during a look that another
/// button holds); cleared on its release.
pub const MOUSE_WALK_LEFT: u32 = 1;
/// The middle button held.
pub const MOUSE_WALK_MIDDLE: u32 = 2;
/// The right button held.
pub const MOUSE_WALK_RIGHT: u32 = 4;
/// Left and right together walk forward: with the forward and autorun keys.
pub const MOUSE_WALK_FORWARD: u32 = MOUSE_WALK_LEFT | MOUSE_WALK_RIGHT;
/// The look buttons (middle, right): one going down ends the click-hold
/// steering.
pub const MOUSE_WALK_LOOK: u32 = MOUSE_WALK_MIDDLE | MOUSE_WALK_RIGHT;
/// All three buttons: the click-hold steering needs the left alone.
pub const MOUSE_WALK_BUTTONS: u32 = MOUSE_WALK_LEFT | MOUSE_WALK_LOOK;

/// The click-hold steering starts once the left button has been held more
/// than this many ms since its press.
pub const HOLD_START_MS: u32 = 0x2ed;
/// Once steering, it re-aims more than this many ms after the last aim.
pub const HOLD_REPEAT_MS: u32 = 99;

/// The last walk target: the one walk-target
/// dedup the click (the mouse down, its pick's plane) and the walk's
/// move send (plane [`LastWalk::DIRECTIONAL`]) share, so each sees the
/// other's last target. Zero until the first walk (assumed).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LastWalk {
    /// The target's `x`.
    pub x: f32,
    /// The target's `y`.
    pub y: f32,
    /// The target's plane; [`LastWalk::DIRECTIONAL`] for a walk's.
    pub plane: u32,
}

impl LastWalk {
    /// The plane of a walk's target.
    pub const DIRECTIONAL: u32 = u32::MAX;
    /// What a stop resets it to (`+inf, +inf`, plane `0`): nothing equals it.
    pub const RESET: Self = Self {
        x: f32::INFINITY,
        y: f32::INFINITY,
        plane: 0,
    };

    /// Whether `(x, y, plane)` is the last target (IEEE `==`: NaN never
    /// equal, `+0 == −0`).
    #[must_use]
    #[allow(clippy::float_cmp, reason = "the client's exact equality")]
    pub fn is(&self, x: f32, y: f32, plane: u32) -> bool {
        self.x == x && self.y == y && self.plane == plane
    }
}

/// The movement keys held this frame (the client's walk key slots; Eden binds
/// the game's default keys in the viewer) and the walk's mouse state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the client's seven independent key slots"
)]
pub struct WalkKeys {
    /// Move forward (`0xad`).
    pub forward: bool,
    /// Move backward (`0xac`).
    pub backward: bool,
    /// Autorun (`0xb7`), forward until cancelled.
    pub autorun: bool,
    /// Turn left (`0xa2`).
    pub turn_left: bool,
    /// Turn right (`0xa3`).
    pub turn_right: bool,
    /// Strafe left (`0x91`).
    pub strafe_left: bool,
    /// Strafe right (`0x92`).
    pub strafe_right: bool,
    /// The mouse bits ([`MOUSE_WALK_LEFT`],
    /// [`MOUSE_WALK_MIDDLE`], [`MOUSE_WALK_RIGHT`]).
    pub mouse: u32,
    /// The camera's direction is detached: with it the right button does not turn
    /// the turn keys into strafes.
    pub camera_detached: bool,
}

/// What a frame asks the caller to send.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WalkSend {
    /// `CtoS 61`.
    MoveDir(OrderMoveDir),
    /// `CtoS 71`.
    Stop(OrderStop),
    /// `CtoS 64`: turning in place, standing.
    Rotate(OrderRotate),
}

/// The walk controller's state between frames.
#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::struct_excessive_bools, reason = "independent walk latches")]
pub struct Walker {
    /// A desired-direction set since the last frame, for the
    /// world's agent ([`World::set_desired_direction`]).
    desired_set: bool,
    /// The player's desired direction; `None` until first read from the
    /// drawn copy.
    desired: Option<[f32; 2]>,
    /// The last frame's forward and strafe signs and turn.
    last_forward: i32,
    last_strafe: i32,
    last_turn: f32,
    /// The turn last ordered.
    last_rotate: f32,
    /// The last walk target, shared with the click's dedup ([`Walker::last_walk_mut`]).
    last_walk: LastWalk,
    /// The left button's press time on the game view, ms, `0` = none
    /// — stamped by the mouse down
    /// ([`Walker::on_mouse_down`]), re-stamped by each steering aim.
    press_ms: u32,
    /// The click-hold steering ran.
    steering: bool,
    /// Where the pointer's ray meets the map this frame (`x, y`), the
    /// steering's aim: the frustum point, then
    /// the map's ray intersection ([`Walker::set_pointer_ground`]).
    pointer_ground: Option<[f32; 2]>,
    /// When the last send went out, ms.
    last_send_ms: u32,
    /// Seconds of turning while moving; `+inf` = no ramp.
    turn_ramp: f32,
    /// Whether the keyboard moved or turned last frame.
    active: bool,
    /// The last frame began a turn after a frame without one: the client
    /// starts the keyboard look.
    look_started: bool,
    /// The walk is off: set when the walk gives up client control and by
    /// walk-to-point, cleared by every game-view button press
    /// ([`Walker::on_button_down`]), by a walk key
    /// ([`Walker::on_walk_key_down`]) and by a walk reset. While set, advancing
    /// the walk sends nothing (no move, stop or turn), takes no direction from
    /// the camera, and the steering's release stops nothing.
    control_removed: bool,
}

impl Default for Walker {
    fn default() -> Self {
        Self {
            desired: None,
            desired_set: false,
            last_forward: 0,
            last_strafe: 0,
            last_turn: 0.0,
            last_rotate: 0.0,
            last_walk: LastWalk::default(),
            press_ms: 0,
            steering: false,
            pointer_ground: None,
            last_send_ms: 0,
            turn_ramp: 0.0,
            active: false,
            look_started: false,
            control_removed: false,
        }
    }
}

impl Walker {
    /// The direction the next move walks along, once known.
    #[must_use]
    pub const fn desired(&self) -> Option<[f32; 2]> {
        self.desired
    }

    /// Whether the keyboard moved or turned on the last frame: the camera then
    /// walks.
    #[must_use]
    pub const fn active(&self) -> bool {
        self.active
    }

    /// Whether the last frame began a turn (the keyboard look's start).
    #[must_use]
    pub const fn look_started(&self) -> bool {
        self.look_started
    }

    /// The last walk target, for the click's dedup (the mouse down): the walk's
    /// own sends and the clicks see one target.
    pub const fn last_walk_mut(&mut self) -> &mut LastWalk {
        &mut self.last_walk
    }

    /// The client-control release / walk-to-point turn the walk off (see the
    /// field): it sends nothing until a button press or a walk key. (Their
    /// autorun-off and zero-time advance are the caller's.)
    pub const fn drop_own_control(&mut self) {
        self.control_removed = true;
    }

    /// A button went down on the game view: the walk is on again.
    pub const fn on_button_down(&mut self) {
        self.control_removed = false;
    }

    /// A walk key was pressed: the walk is on again.
    pub const fn on_walk_key_down(&mut self) {
        self.control_removed = false;
    }

    /// Whether the walk is off for lack of client control.
    #[must_use]
    pub const fn client_control_removed(&self) -> bool {
        self.control_removed
    }

    /// The mouse down's press stamp:
    /// `max(now, 1)` — a left press on the game view that no
    /// agent took, before its pick. The click-hold steering times from it.
    pub fn on_mouse_down(&mut self, now_ms: u32) {
        self.press_ms = now_ms.max(1);
    }

    /// Where the pointer's ray meets the map now (`x, y`), or `None` (it
    /// meets nothing): the click-hold steering's aim.
    pub const fn set_pointer_ground(&mut self, ground: Option<[f32; 2]>) {
        self.pointer_ground = ground;
    }

    /// Whether the click-hold steering is on.
    #[must_use]
    pub const fn steering(&self) -> bool {
        self.steering
    }

    /// The end of the click-hold steering: the desired direction is the
    /// camera's (the camera vector, normalised), the last walk target resets,
    /// and the player stops (the stop order). The mouse walk's camera mode is
    /// not ported.
    fn end_steering(
        &mut self,
        world: &mut World,
        camera: Option<[f32; 2]>,
        out: &mut Vec<WalkSend>,
    ) -> Result<(), WorldError> {
        self.steering = false;
        if let Some([cx, cy]) = camera {
            self.desired = Some(normalised(cx, cy));
        }
        self.last_walk = LastWalk::RESET;
        if let Some(stop) = world.order_stop()? {
            out.push(WalkSend::Stop(stop));
        }
        Ok(())
    }

    /// One frame: `elapsed_s` of frame time at `now_ms` (the client's
    /// clock), the keys held, the camera's forward vector if any.
    /// Returns what to send, in order.
    ///
    /// # Errors
    ///
    /// The world's, from [`World::order_move_dir`] / [`World::order_stop`].
    #[allow(
        clippy::too_many_lines,
        reason = "one client routine, kept in its order"
    )]
    pub fn advance(
        &mut self,
        world: &mut World,
        keys: WalkKeys,
        elapsed_s: f32,
        now_ms: u32,
        camera: Option<[f32; 2]>,
        paths: &dyn MovePaths,
    ) -> Result<Vec<WalkSend>, WorldError> {
        let mut out = Vec::new();
        self.look_started = false;
        let Some(player) = world.local_player().map(|p| p.agent) else {
            return Ok(out);
        };
        let Some(drawn) = world.motion(player).copied() else {
            return Ok(out);
        };
        let pos = world.drawn_point(player)?;
        let mut desired = *self.desired.get_or_insert(drawn.direction);
        // The look's desired-direction set reaches the agent
        // (its face timer arms), then the timer's fire (first person only).
        if std::mem::take(&mut self.desired_set) {
            world.set_desired_direction(desired);
        }
        if let Some(turn) = world.face_timer()? {
            out.push(WalkSend::Rotate(turn));
        }

        // The mouse's end of the steering, as the events would run it: the
        // left released (the mouse up clears the press), or a look button
        // held (the button state).
        if keys.mouse & MOUSE_WALK_LEFT == 0 {
            self.press_ms = 0;
        }
        // With the walk off, the release stops nothing.
        if self.steering
            && !self.control_removed
            && (keys.mouse & MOUSE_WALK_LEFT == 0 || keys.mouse & MOUSE_WALK_LOOK != 0)
        {
            self.end_steering(world, camera, &mut out)?;
            desired = self.desired.unwrap_or(desired);
        }
        // The click-hold steering: the left button
        // alone, held since a press on the game view, takes the frame — no key
        // is read. Past `HOLD_START_MS` (then every `HOLD_REPEAT_MS`) it walks
        // toward the ground under the pointer and re-stamps the press.
        if keys.mouse & MOUSE_WALK_BUTTONS == MOUSE_WALK_LEFT && self.press_ms != 0 {
            let held = now_ms.wrapping_sub(self.press_ms);
            if held > HOLD_START_MS || (self.steering && held > HOLD_REPEAT_MS) {
                // With the walk off, no aim is sent.
                if let Some([gx, gy]) = self.pointer_ground.filter(|_| !self.control_removed) {
                    let toward = [gx - pos.x, gy - pos.y];
                    self.send_move_dir(world, pos, toward, 1, 0, true, paths, &mut out)?;
                }
                self.steering = true;
                self.press_ms = now_ms;
            }
            self.active = false;
            return Ok(out);
        }

        let strafe_keys = i32::from(keys.strafe_right).saturating_sub(i32::from(keys.strafe_left));
        // Both buttons walk forward as the key does.
        let forward_any =
            keys.forward || keys.autorun || keys.mouse & MOUSE_WALK_FORWARD == MOUSE_WALK_FORWARD;
        let linear = forward_any != keys.backward;
        let balanced = keys.strafe_left == keys.strafe_right;
        // The right button held, the camera attached: the turn keys strafe
        // (`strafe − left + right`, no turn) — mouse-look strafing.
        let look_strafe = keys.mouse & MOUSE_WALK_RIGHT != 0 && !keys.camera_detached;
        #[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
        let still = drawn.velocity_at(world.now()) == [0.0, 0.0];
        let (mut turn, strafe) = if look_strafe {
            let strafe = strafe_keys
                .saturating_sub(i32::from(keys.turn_left))
                .saturating_add(i32::from(keys.turn_right));
            (0.0, strafe)
        } else if !linear && balanced && !still {
            // Still walking out a move with no walk keys: no turn
            // (its velocity non-zero).
            (0.0, 0)
        } else {
            let turn = f32::from(i8::from(keys.turn_left)) - f32::from(i8::from(keys.turn_right));
            (turn, strafe_keys)
        };
        let moving = linear || strafe != 0;
        #[allow(clippy::float_cmp, reason = "the client tests the exact zeros")]
        let idle = !moving
            && turn == 0.0
            && self.last_forward == 0
            && self.last_strafe == 0
            && self.last_turn == 0.0;
        if idle {
            return Ok(out);
        }
        if moving
            && !self.active
            && !self.control_removed
            && let Some([cx, cy]) = camera
        {
            desired = normalised(cx, cy);
        }
        // The turn-while-moving ramp.
        let turning = turn != 0.0;
        if turning && moving {
            let ramp = self.turn_ramp;
            if ramp < RAMP_FIRST_S {
                turn *= RAMP_FIRST;
            } else if ramp < RAMP_SECOND_S {
                turn *= RAMP_SECOND;
            } else if ramp < RAMP_THIRD_S {
                turn *= RAMP_THIRD;
            }
            self.turn_ramp = elapsed_s + ramp;
        } else {
            self.turn_ramp = if turning { f32::INFINITY } else { 0.0 };
        }
        let forward = i32::from(forward_any).saturating_sub(i32::from(keys.backward));
        // With the walk off: no turn of the desired direction and no send; the
        // frame's keys are still kept as the last ones, the send time is not.
        if self.control_removed {
            self.last_forward = forward;
            self.last_strafe = strafe;
            #[allow(clippy::float_cmp, reason = "the client tests the exact zeros")]
            let look_started = turn != 0.0 && self.last_turn == 0.0;
            self.look_started = look_started;
            self.last_turn = turn;
            self.active = moving || turn != 0.0;
            return Ok(out);
        }
        if turn != 0.0 {
            let angle = elapsed_s * turn * TURN_RATE + atan2(desired[1], desired[0]);
            desired = cos_sin(angle);
        }
        self.desired = Some(desired);
        let walk = walk_vector(desired, forward, strafe, linear);

        #[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
        let rotate_changed = turn != self.last_rotate;
        let keys_changed = forward != self.last_forward || strafe != self.last_strafe;
        let send_now = if keys_changed {
            if rotate_changed {
                self.rotate(world, turn, &mut out)?;
            }
            true
        } else {
            #[allow(clippy::float_cmp, reason = "the client tests the exact zero")]
            let steady = self.last_turn == 0.0 || turn != 0.0;
            if steady && moving {
                if rotate_changed {
                    self.rotate(world, turn, &mut out)?;
                    true
                } else {
                    self.off_target(pos, walk, now_ms)
                }
            } else {
                if rotate_changed {
                    self.rotate(world, turn, &mut out)?;
                }
                !steady
            }
        };
        let stamp = if send_now {
            if moving {
                self.send_move_dir(world, pos, walk, forward, strafe, true, paths, &mut out)?;
            } else {
                self.last_walk = LastWalk::RESET;
                if let Some(stop) = world.order_stop()? {
                    out.push(WalkSend::Stop(stop));
                }
            }
            true
        } else {
            if moving && now_ms.wrapping_sub(self.last_send_ms) > REPREDICT_AFTER_MS {
                let gap = self.turn_from_target(pos, walk);
                // `0.0003 <= gap`: a NaN gap does not re-predict.
                if gap >= AIM_LATE_SQ {
                    self.send_move_dir(world, pos, walk, forward, strafe, false, paths, &mut out)?;
                }
            }
            rotate_changed
        };
        if stamp {
            self.last_send_ms = now_ms;
        }
        self.last_forward = forward;
        self.last_strafe = strafe;
        #[allow(clippy::float_cmp, reason = "the client tests the exact zeros")]
        let look_started = turn != 0.0 && self.last_turn == 0.0;
        self.look_started = look_started;
        self.last_turn = turn;
        self.active = moving || turn != 0.0;
        Ok(out)
    }

    /// The walk's rotate: a turn equal to the last one
    /// ordered (exact compare) does nothing; else it is
    /// remembered and the rotate order `(turn)` runs
    /// ([`World::order_rotate`]).
    fn rotate(
        &mut self,
        world: &mut World,
        turn: f32,
        out: &mut Vec<WalkSend>,
    ) -> Result<(), WorldError> {
        #[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
        if turn == self.last_rotate {
            return Ok(());
        }
        self.last_rotate = turn;
        if let Some(sent) = world.order_rotate(turn)? {
            out.push(WalkSend::Rotate(sent));
        }
        Ok(())
    }

    /// The far-from-target test: within 256 units of the last target, re-send;
    /// else re-send only when the walk has turned from it — not before
    /// [`AIM_HOLD_MS`], by [`AIM_SOON_SQ`] before [`AIM_LATE_MS`], by
    /// [`AIM_LATE_SQ`] after.
    fn off_target(&self, pos: eden_pathing::MapPoint, walk: [f32; 2], now_ms: u32) -> bool {
        let (tx, ty) = (self.last_walk.x, self.last_walk.y);
        let dx = tx - pos.x;
        let dy = ty - pos.y;
        let dist_sq = dx * dx + dy * dy;
        // `65536.0 <= d²`: nearer, or NaN, re-sends.
        let far = RESEND_NEAR_SQ <= dist_sq;
        if !far {
            return true;
        }
        let since = now_ms.wrapping_sub(self.last_send_ms);
        let threshold = if since < AIM_LATE_MS {
            if since < AIM_HOLD_MS {
                return false;
            }
            AIM_SOON_SQ
        } else {
            AIM_LATE_SQ
        };
        // `|walk − unit(target − pos)|² < threshold` holds; NaN re-sends.
        let holds = self.turn_from_target(pos, walk) < threshold;
        !holds
    }

    /// `|walk − unit(target − pos)|²`, the unit by the table root.
    fn turn_from_target(&self, pos: eden_pathing::MapPoint, walk: [f32; 2]) -> f32 {
        let (tx, ty) = (self.last_walk.x, self.last_walk.y);
        let dx = tx - pos.x;
        let dy = ty - pos.y;
        let inv = eden_compat::table_inv_sqrt(dx * dx + dy * dy);
        let ex = walk[0] - dx * inv;
        let ey = walk[1] - dy * inv;
        ex * ex + ey * ey
    }

    /// The move send: the target [`WALK_REACH`] ahead; nothing when it is the
    /// target last sent; with `send`, remembered and sent.
    #[allow(
        clippy::too_many_arguments,
        reason = "the client routine's own argument list"
    )]
    fn send_move_dir(
        &mut self,
        world: &mut World,
        pos: eden_pathing::MapPoint,
        walk: [f32; 2],
        forward: i32,
        strafe: i32,
        send: bool,
        paths: &dyn MovePaths,
        out: &mut Vec<WalkSend>,
    ) -> Result<(), WorldError> {
        let dir = normalised(walk[0], walk[1]);
        let target = [WALK_REACH * dir[0] + pos.x, WALK_REACH * dir[1] + pos.y];
        // The last walk target `== (target, −1)` sends nothing.
        if self
            .last_walk
            .is(target[0], target[1], LastWalk::DIRECTIONAL)
        {
            return Ok(());
        }
        if send {
            self.last_walk = LastWalk {
                x: target[0],
                y: target[1],
                plane: LastWalk::DIRECTIONAL,
            };
        }
        let order = world.order_move_dir(dir, WALK_REACH, forward, strafe, send, paths)?;
        if let Some(sent) = order.send {
            out.push(WalkSend::MoveDir(sent));
        }
        Ok(())
    }
}

impl camera::DesiredDirection for Walker {
    fn desired(&self) -> Option<[f32; 2]> {
        self.desired
    }

    /// The player's desired direction.
    fn set_desired(&mut self, dir: [f32; 2]) {
        self.desired = Some(dir);
        self.desired_set = true;
    }
}

/// The walk vector: `forward · dir`, the strafe perpendicular `strafe ·
/// (dir.y, −dir.x)`; both together normalised, a forward diagonal counting
/// forward twice (`ahead + ahead + side`), a backward one once.
fn walk_vector(dir: [f32; 2], forward: i32, strafe: i32, linear: bool) -> [f32; 2] {
    let (f, s) = (sign(forward), sign(strafe));
    let ahead = [dir[0] * f, dir[1] * f];
    let side = [dir[1] * s, s * -dir[0]];
    if linear && strafe != 0 {
        let [x, y] = if forward < 1 {
            [ahead[0] + side[0], side[1] + ahead[1]]
        } else {
            [ahead[0] + ahead[0] + side[0], side[1] + ahead[1] + ahead[1]]
        };
        normalised(x, y)
    } else if linear {
        ahead
    } else {
        side
    }
}

/// A key sign as the client converts it (`(float)(int)`).
fn sign(v: i32) -> f32 {
    f32::from(i8::try_from(v.signum()).unwrap_or(0))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod rotate_tests;

#[cfg(test)]
mod mouse_tests;

#[cfg(test)]
mod hold_tests;

#[cfg(test)]
mod slide_tests;

#[cfg(test)]
mod log_replay;
