//! The agent view's input and camera: the keyboard through the binds, the
//! walk and free-camera keys, mouse / pad / walk prefs, the wheel and
//! look, walk clicks, the observer camera and the camera shakes.

use eden_client::agent_model::synthetic::SyntheticAgents;
use eden_client::keybinds::{GameKey, GameKeys, KeyBinds, KeySlot};
use eden_client::pick::{ClickOutcome, PickCamera};
use eden_client::walk::camera::frame_look_delta;
use eden_client::world::OrderMove;
use eden_pathing::MapPoint;

use super::Live;
use super::api::terrain_altitude;
use super::dev_settings::DevSettings;
use super::mouse_walk::MouseWalk;
pub use eden_base::world_types::ObserverPick;

use super::{inner_of, live_mut_of, live_of};
#[cfg(test)]
pub(super) use eden_base::keybinds_file::{KEYBINDS_FILE, read_keybinds_at, save_keybinds_at};
pub use eden_base::keybinds_file::{key_binds, keybinds_path};
use eden_base::world_types::HoverPointer;
pub use eden_base::world_types::TouchInput;

/// The observer camera's target is the agent's position with `z − 100`.
pub(super) const OBSERVER_RAISE: f32 = 100.0;

/// The observer box's Auto tick, each frame from the world UI (`false`
/// off observer mode).
pub fn set_observer_auto(content: Option<&crate::map_load::content::MapContent>, on: bool) {
    if let Some(mut live) = live_mut_of(content) {
        live.observer_auto_on = on;
    }
}

/// The viewer chose a viewpoint: the free camera goes back to it once it is
/// there ([`Live::observer_view`]).
pub fn observer_pick(content: Option<&crate::map_load::content::MapContent>, pick: ObserverPick) {
    if let Some(inner) = inner_of(content) {
        let mut live = inner.live.borrow_mut();
        if live.keys.debug_camera() {
            live.observer_pick = Some((pick, 0.0));
        }
    }
}

/// Whether the observer's free camera flies.
pub fn observer_free(content: Option<&crate::map_load::content::MapContent>) -> bool {
    inner_of(content).is_some_and(|inner| {
        let live = inner.live.borrow();
        live.observing && live.keys.debug_camera()
    })
}

/// Whether the session observes.
pub fn observes(content: Option<&crate::map_load::content::MapContent>) -> bool {
    live_of(content).is_some_and(|live| live.observing)
}

/// A key went elsewhere than to the camera ([`GameKeys::chord`]).
pub fn observer_chord(content: Option<&crate::map_load::content::MapContent>) {
    if let Some(mut live) = live_mut_of(content) {
        live.keys.chord();
    }
}

/// The observer's camera agent (`172 ObserverViewpointAgent`, with its
/// count), each frame from the world UI; `None` off observer mode or before
/// a `172`. `observing`: the session's observer flag.
pub fn set_observer_follow(
    content: Option<&crate::map_load::content::MapContent>,
    follow: Option<(u32, u64)>,
    observing: bool,
) {
    if let Some(inner) = inner_of(content) {
        let mut live = inner.live.borrow_mut();
        live.observer_follow = follow;
        // The walk keys drive nothing while observing (`GameKeys::set_observing`).
        live.keys.set_observing(observing);
        if live.observing != observing {
            live.observing = observing;
            live.leave_free_camera();
        }
    }
}

/// The observer's `173` marker, each frame from the
/// world UI: its `id`, its game point `xy` (the session's marker) and the viewpoint's
/// count; the camera point stands on the ground there, `z − 100`
/// (as the observer camera starts). Assumed: the ground is the terrain heightmap
/// ([`terrain_altitude`]). No ground there: no point.
pub fn set_observer_marker(
    content: Option<&crate::map_load::content::MapContent>,
    id: Option<u32>,
    marker: Option<([f32; 2], u64)>,
) {
    let point = marker.and_then(|(xy, count)| {
        let z = terrain_altitude(content, xy)?;
        Some(([xy[0], xy[1], z - OBSERVER_RAISE], count))
    });
    if let Some(inner) = inner_of(content) {
        let mut live = inner.live.borrow_mut();
        live.observer_marker = point;
        live.observer_marker_id = id;
    }
}

/// A frame's camera and window, the pick's (the hover's and the steering's
/// this frame's; a queued click's the one its frame was drawn with,
/// [`Live::shown_click_view`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ClickView {
    pub(super) camera: PickCamera,
    pub(super) window: [u32; 2],
}

/// Whether a press of `ui_key` is the free camera's alone: Space or Ctrl
/// while the debug camera is on (`game_keys::is_debug_vertical_key`). Such
/// a press skips the game layer and the name filters (`map_view::keys`), so
/// Space runs no Interact (`world_ui::calls`) and Ctrl holds neither the
/// all-names tags nor the alert (OURS). Its repeats and
/// release follow the press. Outside the free camera both keys are as
/// before.
pub fn free_camera_owns(
    content: Option<&crate::map_load::content::MapContent>,
    ui_key: u8,
    pressed: bool,
) -> bool {
    inner_of(content)
        .is_some_and(|inner| owns_vertical_key(&inner.live.borrow().keys, ui_key, pressed))
}

/// [`free_camera_owns`] on the world's keys.
pub(super) fn owns_vertical_key(keys: &GameKeys, ui_key: u8, pressed: bool) -> bool {
    pressed
        && keys.debug_camera()
        && eden_client::keybinds::game_keys::is_debug_vertical_key(ui_key)
}

/// Whether the map view's keyboard is the game's ([`Live::holds_keyboard`]).
/// The walk and the debug camera (raw keys) then share it
/// through [`GameKeys`]. The view also gives way to a focused text box
/// (`MapView::keyboard_captured`).
pub fn walks(content: Option<&crate::map_load::content::MapContent>) -> bool {
    live_of(content).is_some_and(|live| live.holds_keyboard())
}

/// `GW::Agents::Move(x, y)` (plane 0) from a `Move` hotkey: the
/// walk click's move order (autorun off first, as in
/// a walk to a point), its `CtoS 62` queued for the link.
pub fn walk_to(content: Option<&crate::map_load::content::MapContent>, at: [f32; 2]) {
    let Some(mut live) = live_mut_of(content) else {
        return;
    };
    // A detached view orders no walk.
    if live.detached {
        return;
    }
    let dest = MapPoint {
        x: at[0],
        y: at[1],
        plane: 0,
    };
    if let Err(error) = live.walk_to_point(dest) {
        tracing::debug!(%error, "move hotkey: no walk");
    }
}

/// Whether the follow camera's mouse look holds the pointer after this
/// frame's [`walk_frame`] ([`MouseWalk::looking`]): the map view captures
/// the pointer and hides the cursor for it.
pub fn mouse_looking(content: Option<&crate::map_load::content::MapContent>) -> bool {
    live_of(content).is_some_and(|live| live.mouse.looking())
}

/// One key the platform withheld from egui for the game: its key code
/// through the view's `binds` into the walk, the debug camera's keys, or its
/// toggle (`unlocked`: always).
pub fn on_key(
    content: Option<&crate::map_load::content::MapContent>,
    binds: &KeyBinds,
    ui_key: u8,
    pressed: bool,
    repeat: bool,
    unlocked: bool,
) {
    let Some(mut live) = live_mut_of(content) else {
        return;
    };
    let outcome = walk_key(&mut live, binds, ui_key, pressed, repeat, unlocked);
    match outcome {
        GameKey::DebugCamera(on) => eden_base::report(&format_args!(
            "free camera {}",
            if on { "on" } else { "off" }
        )),
        GameKey::CancelAction if live.detached => {}
        GameKey::CancelAction => live.cancel_action(),
        GameKey::Walk | GameKey::Debug | GameKey::Unused => {}
    }
}

/// A pad action no key carries (`world_ui::gamepad`): [`on_key`]'s walk and
/// Cancel Action for the action itself.
pub fn on_pad_action(
    content: Option<&crate::map_load::content::MapContent>,
    binds: &KeyBinds,
    action: eden_client::keybinds::KeyAction,
    pressed: bool,
) {
    let Some(mut live) = live_mut_of(content) else {
        return;
    };
    if live.detached {
        return;
    }
    match live.keys.on_action(action, pressed, binds) {
        GameKey::Walk if pressed => {
            live.walk_key_down = true;
            live.walker_mut().on_walk_key_down();
        }
        GameKey::CancelAction => live.cancel_action(),
        _ => {}
    }
}

/// The mobile interface's autorun button: what a press of the Autorun key
/// does to the walk.
pub fn toggle_autorun(content: Option<&crate::map_load::content::MapContent>) {
    if let Some(inner) = inner_of(content) {
        let mut live = inner.live.borrow_mut();
        if !live.detached && live.keys.toggle_auto() {
            live.walk_key_down = true;
            live.walker_mut().on_walk_key_down();
        }
    }
}

/// Whether the player runs on by itself.
pub fn autorun(content: Option<&crate::map_load::content::MapContent>) -> bool {
    live_of(content).is_some_and(|live| live.keys.walk_keys().autorun)
}

/// The walk's side of one game key on `live` ([`on_key`]). Detached, the
/// debug camera stays on (no toggle) and Cancel Action orders nothing.
///
/// Only a first press reaches the walk, not the OS auto-repeat of a held key.
/// So a movement key held while an attack, interact or pickup order is given
/// does not walk over the order's approach; a new press of a walk key does.
pub fn walk_key(
    live: &mut Live,
    binds: &KeyBinds,
    ui_key: u8,
    pressed: bool,
    repeat: bool,
    unlocked: bool,
) -> GameKey {
    let unlocked = unlocked && !live.detached;
    let outcome = game_key(&mut live.keys, binds, ui_key, pressed, repeat, unlocked);
    if matches!(outcome, GameKey::Walk) && pressed && !repeat {
        live.walk_key_down = true;
        live.walker_mut().on_walk_key_down();
    }
    outcome
}

/// Input in the world since the last call: a left press on the game view
/// during a look (`MouseWalk::take_pressed`) or a walk key's press the walk
/// took: both close the interaction dialogs.
pub fn take_world_input(content: Option<&crate::map_load::content::MapContent>) -> bool {
    let Some(mut live) = live_mut_of(content) else {
        return false;
    };
    let key = std::mem::take(&mut live.walk_key_down);
    live.mouse.take_pressed() || key
}

/// Ctrl+Shift+F taken ahead of the game layer (`map_view::keys`): the debug
/// camera on or off. The caller checked the unlock and the meta state, from the
/// OS modifiers — not from the keys the walk saw, which a focused edit or a
/// bound action may have taken (F is `TargetSelf`).
pub fn toggle_free_camera(content: Option<&crate::map_load::content::MapContent>) {
    set_free_camera(content, None);
}

/// The debug camera on (`Some(true)`, `/cam unlock`), off (`/cam lock`) or
/// flipped (`None`, [`toggle_free_camera`]).
pub fn set_free_camera(content: Option<&crate::map_load::content::MapContent>, to: Option<bool>) {
    let Some(mut live) = live_mut_of(content) else {
        return;
    };
    // A detached view keeps the debug camera.
    if live.detached {
        return;
    }
    let on = to.unwrap_or(!live.keys.debug_camera());
    live.keys.set_debug_camera(on);
    eden_base::report(&format_args!(
        "free camera {}",
        if on { "on" } else { "off" }
    ));
}

/// [`GameKeys::on_key`] for a platform key code (every code it sends is a
/// slot; anything else does nothing).
pub fn game_key(
    keys: &mut GameKeys,
    binds: &KeyBinds,
    ui_key: u8,
    pressed: bool,
    repeat: bool,
    unlocked: bool,
) -> GameKey {
    KeySlot::new(ui_key).map_or(GameKey::Unused, |slot| {
        keys.on_key(slot, pressed, repeat, binds, unlocked)
    })
}

/// The map view's frame for the walk: the game camera, then the
/// walk keys and the vector the walk snaps to on its first moving frame.
///
/// While the set has a local player the camera is the client's
/// (`eden_client::walk::camera`): the follow camera,
/// or the GM debug camera while it is toggled on (its
/// raw keys come through [`on_key`]).
/// `steering`'s secondary drag is its mouse look and the wheel over the map
/// its zoom, and its pose replaces `orbit`. The walk seeds from the
/// camera's vector, as in the client; without it (no player drawn yet)
/// the player's facing stands in. `dev`'s smoothing switch applies. The
/// agents step here too ([`Live::simulate`]), before the camera, so the
/// camera follows this frame's drawn player, as in the client;
/// `animate` then draws what was stepped.
pub fn walk_frame(
    content: Option<&crate::map_load::content::MapContent>,
    ctx: &egui::Context,
    steering: Option<&egui::Response>,
    orbit: &mut Option<eden_render::controls::Orbit>,
    dev: DevSettings,
) {
    let Some(inner) = inner_of(content) else {
        return;
    };
    let mut live = inner.live.borrow_mut();
    // The window: new agent models load off the frame thread.
    live.loads.background = true;
    live.apply_dev(dev);
    let dt = live.frame_dt();
    track_buttons(&mut live.mouse, ctx, steering);
    if ctx.input(|input| input.events.iter().any(is_click)) {
        live.keys.chord();
    }
    let input = camera_input(ctx, steering, live.mouse);
    let ground = eden_base::ground::Ground::of(&inner.terrain);
    let height = |p: MapPoint| ground.position((p.x, p.y)).map(|[_, _, z]| z);
    let pick = inner.pick.as_deref();
    let from = orbit.as_ref().map(|o| (o.eye(), o.focus()));
    let view = live
        .advance_frame(dt, input, pick, &height)
        .or_else(|| live.observer_view(dt, input, pick, from));
    if let Some((eye, look)) = view {
        let pose = eden_mapdraw::map_controls::map_basis()
            .and_then(|basis| eden_render::controls::Orbit::from_eye(basis, eye, look));
        match pose {
            Ok(pose) => *orbit = Some(pose),
            Err(error) => tracing::debug!(%error, "follow camera: no orbit for this pose"),
        }
    }
}

/// The Options window's invert box (pref flag `0x16`) on the follow camera, each
/// frame (`eden_feeds::options`).
pub fn apply_camera_prefs(
    content: Option<&crate::map_load::content::MapContent>,
    prefs: eden_client::options::CameraPrefs,
) {
    let Some(inner) = inner_of(content) else {
        return;
    };
    if let Some(camera) = inner.live.borrow_mut().camera.as_mut() {
        camera.set_invert(prefs.invert);
        camera.set_rotation_speed(prefs.rotation_speed);
    }
    inner.live.borrow_mut().apply_view_qol(prefs);
}

/// The Options window's "Disable mouse walking" box (pref flag `0x17`, stored as
/// "walking on") on the walk click, each frame. With it checked, a left press on the
/// ground neither orders a move nor starts the click-hold steering; an agent press still
/// selects.
pub fn apply_mouse_prefs(
    content: Option<&crate::map_load::content::MapContent>,
    mouse_walking: bool,
) {
    let Some(inner) = inner_of(content) else {
        return;
    };
    inner.live.borrow_mut().mouse_walk_off = !mouse_walking;
}

/// The pad's sticks (left, right) this frame, from the world
/// UI (`GamepadHost::sticks`): the right stick looks
/// (`eden_client::walk::camera::gamepad::look_delta`), the left walks.
pub fn apply_pad_sticks(
    content: Option<&crate::map_load::content::MapContent>,
    sticks: [[f32; 2]; 2],
) {
    let Some(inner) = inner_of(content) else {
        return;
    };
    inner.live.borrow_mut().pad_sticks = sticks;
}

/// The mobile interface's touches this frame ([`Live::touch`]).
pub fn apply_touch(content: Option<&crate::map_load::content::MapContent>, touch: TouchInput) {
    if let Some(mut live) = live_mut_of(content) {
        live.touch(touch);
    }
}

impl Live {
    /// One frame's touches. The stick's first tilt is what a walk key's
    /// press is to the walk and to the open dialogs.
    pub(super) fn touch(&mut self, touch: TouchInput) {
        if touch.stop {
            self.keys.stop_auto();
        }
        let starts = touch.autorun && !self.keys.walk_keys().autorun && self.keys.toggle_auto();
        if starts
            || touch.walk.iter().any(|&c| c != 0.0) && self.touch_walk.iter().all(|&c| c == 0.0)
        {
            self.walk_key_down = true;
            self.walker_mut().on_walk_key_down();
        }
        self.touch_walk = touch.walk;
        let [x, y] = self.touch_look;
        self.touch_look = [x + touch.look[0], y + touch.look[1]];
    }
}

/// The left stick as walk keys. **OURS**: the client
/// walks the stick's own direction relative to the
/// camera; Eden's walk takes key
/// slots, so a stick past half travel presses the forward / backward /
/// strafe slot its axis points to.
pub(super) fn pad_walk(
    stick: [f32; 2],
    keys: eden_client::walk::WalkKeys,
) -> eden_client::walk::WalkKeys {
    const PRESS: f32 = 0.5;
    eden_client::walk::WalkKeys {
        forward: keys.forward || stick[1] > PRESS,
        backward: keys.backward || stick[1] < -PRESS,
        strafe_left: keys.strafe_left || stick[0] < -PRESS,
        strafe_right: keys.strafe_right || stick[0] > PRESS,
        ..keys
    }
}

/// The Options window's "Double tap forward to auto run, backward to flip"
/// box (pref flag `0x42`) on the walk keys, each frame
/// (`eden_client::keybinds::WalkInput`).
pub fn apply_walk_prefs(content: Option<&crate::map_load::content::MapContent>, double_tap: bool) {
    let Some(inner) = inner_of(content) else {
        return;
    };
    inner.live.borrow_mut().keys.set_double_tap(double_tap);
}

/// The mouse the follow camera reads this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CameraInput {
    /// The mouse look's delta, y up
    /// ([`eden_client::walk::camera::frame_look_delta`]): the secondary
    /// drag's raw motion in device pixels, else the cursor's.
    pub(super) look: [f32; 2],
    /// Wheel notches, positive rolled forward (away
    /// from the user), which zooms in.
    pub(super) wheel: f32,
    /// The middle-button zoom drag's `dy` in frame space, y up, device
    /// pixels, and the window's height it counts against
    /// (`FollowCamera::on_mouse_zoom`, OURS).
    pub(super) zoom: f32,
    /// See [`CameraInput::zoom`].
    pub(super) height: f32,
}

/// As in the client, a wheel step under one notch
/// (`|v| < 120`: a high-resolution wheel's fine steps) is dropped; a notch is
/// `v / 120`.
const WHEEL_MIN_NOTCHES: f32 = 1.0;

/// The frame's wheel: the sum of each
/// event's notches, the wheel's own sign (winit `LineDelta.y` =
/// `WM_MOUSEWHEEL / 120`, forward positive — the opposite of the free
/// viewer's `map_controls::wheel_notches`), an event under
/// [`WHEEL_MIN_NOTCHES`] dropped.
fn client_wheel(events: &[egui::Event]) -> f32 {
    events
        .iter()
        .map(|event| -eden_mapdraw::map_controls::wheel_notches(std::slice::from_ref(event)))
        .filter(|notches| notches.abs() >= WHEEL_MIN_NOTCHES)
        .sum()
}

/// A button's press but the look's.
pub(super) const fn is_click(event: &egui::Event) -> bool {
    matches!(
        event,
        egui::Event::PointerButton {
            button,
            pressed: true,
            ..
        } if !matches!(button, egui::PointerButton::Secondary)
    )
}

/// The frame's pointer buttons into `mouse` from `steering`, the map's
/// response: a press over the map counts, also mid-drag.
pub(super) fn track_buttons(
    mouse: &mut MouseWalk,
    ctx: &egui::Context,
    steering: Option<&egui::Response>,
) {
    if let Some(response) = steering {
        let on_map = response.contains_pointer() || response.dragged();
        ctx.input(|input| mouse.frame(&input.events, on_map, input.pointer.any_down()));
    }
}

/// The look, the wheel and the zoom drag from `steering`, the map's
/// response, with `mouse`'s buttons held: the mouse look arms
/// ([`MouseWalk::looking`], [`MouseWalk::zooming`]) — not egui's drag, which
/// any button's release ends.
pub(super) fn camera_input(
    ctx: &egui::Context,
    steering: Option<&egui::Response>,
    mouse: MouseWalk,
) -> CameraInput {
    let Some(response) = steering else {
        return CameraInput::default();
    };
    let looking = mouse.looking();
    let zooming = mouse.zooming();
    let hovered = response.hovered();
    ctx.input(|input| {
        let cursor = input.pointer.delta();
        // Raw motion only: the look's press captured the
        // pointer at once (`MapView::camera_press`), so the look and the zoom
        // drag never read the accelerated cursor.
        let raw = input
            .events
            .iter()
            .fold([0.0_f32; 2], |[x, y], event| match event {
                egui::Event::MouseMoved(delta) => [x + delta.x, y + delta.y],
                _ => [x, y],
            });
        let look = if looking {
            let ppp = input.pixels_per_point;
            let look = frame_look_delta(raw);
            // `RUST_LOG=eden_cli=trace`: what a look that does not turn read.
            tracing::trace!(
                raw_x = raw[0],
                raw_y = raw[1],
                cursor_x = cursor.x,
                cursor_y = cursor.y,
                ppp,
                "follow camera: mouse look"
            );
            look
        } else {
            [0.0, 0.0]
        };
        let wheel = if hovered {
            client_wheel(&input.events)
        } else {
            0.0
        };
        let ppp = input.pixels_per_point;
        let [_, zoom] = if zooming {
            frame_look_delta(raw)
        } else {
            [0.0, 0.0]
        };
        CameraInput {
            look,
            wheel,
            zoom,
            height: input.content_rect().height() * ppp,
        }
    })
}

/// The map view's left click: `clicked` passed through (the triage aim's),
/// and each left **press** on the map this frame queued as a walk click,
/// at its own pixel (the walk acts on mouse-down:
/// a press that moves before its release, or two in one frame, is still a
/// click) — unless the view's triage capture is aiming, which takes the click
/// itself, or the press came while another button held the look (that press
/// does not walk, [`MouseWalk::left_clicks`]). `_pointer`: the
/// pointer's pixel, which each press carries for itself.
pub fn on_click(
    armed: bool,
    agents: Option<&super::MapAgents>,
    map: Option<&egui::Response>,
    _pointer: Option<[u32; 2]>,
) -> bool {
    let clicked = map.is_some_and(egui::Response::clicked);
    if let (Some(response), false, Some(inner)) =
        (map, armed, agents.and_then(|agents| agents.inner.as_ref()))
    {
        queue_walk_clicks(&mut inner.live.borrow_mut(), response);
    }
    clicked
}

/// [`on_click`]'s queue: this frame's left presses on `map` (its own layer,
/// not under an egui window) that are clicks ([`MouseWalk::left_clicks`]),
/// each at its window pixel.
pub(super) fn queue_walk_clicks(live: &mut Live, map: &egui::Response) {
    let ctx = &map.ctx;
    let ppp = ctx.pixels_per_point();
    let extent = window_extent(ctx.content_rect().size(), ppp);
    let events = ctx.input(|input| input.events.clone());
    let on_map =
        |pos: egui::Pos2| map.rect.contains(pos) && ctx.layer_id_at(pos) == Some(map.layer_id);
    let clicks = live.mouse.left_clicks(&events, on_map);
    let time = ctx.input(|input| input.time);
    for pixel in clicks
        .into_iter()
        .filter_map(|pos| eden_mapdraw::map_controls::pointer_pixel(pos, ppp, extent))
    {
        #[allow(
            clippy::cast_precision_loss,
            reason = "window pixels, under u16's range"
        )]
        let at = [pixel[0] as f32, pixel[1] as f32];
        let double = live.double_click.press(0, at, time);
        live.clicks.push((pixel, double));
    }
}

/// After a walk click's pick: no agent took it, so the walk gets the press, which
/// the click-hold steering times from;
/// an agent's press stamps nothing.
pub(super) fn stamp_press(set: Option<&mut SyntheticAgents>, outcome: ClickOutcome) {
    if !matches!(outcome, ClickOutcome::Agent(_))
        && let Some(set) = set
    {
        set.mouse_down();
    }
}

/// A window of `size` points at `ppp` in whole device pixels, as
/// `pointer_pixel` takes it (a negative or non-finite size is empty).
fn window_extent(size: egui::Vec2, ppp: f32) -> [u32; 2] {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "rounded and clamped to u16's range first"
    )]
    let whole = |v: f32| (v * ppp).round().clamp(0.0, f32::from(u16::MAX)) as u32;
    [whole(size.x), whole(size.y)]
}

/// The pointer for the hover pick ([`Live::hover_frame`]); the map view sets
/// it every frame.
pub fn set_pointer(content: Option<&crate::map_load::content::MapContent>, pointer: HoverPointer) {
    if let Some(inner) = inner_of(content) {
        let mut live = inner.live.borrow_mut();
        live.hover_pin.pointer(pointer);
        live.pointer = pointer;
    }
}

/// A cinematic's statements 21 / 22 on the follow
/// camera's shake, the camera's one shake.
pub fn camera_shakes(
    content: Option<&crate::map_load::content::MapContent>,
    orders: &[eden_base::world_types::ShakeOrder],
) {
    if orders.is_empty() {
        return;
    }
    if let Some(inner) = inner_of(content)
        && let Some(camera) = inner.live.borrow_mut().camera.as_mut()
    {
        for order in orders {
            order.apply(camera);
        }
    }
}

/// The shake offset the follow camera last added
/// (`FollowCamera::shake_offset`), for the cinematic's view.
pub fn camera_shake_offset(
    content: Option<&crate::map_load::content::MapContent>,
) -> Option<[f32; 3]> {
    let inner = inner_of(content)?;
    inner.live.borrow().camera.as_ref()?.shake_offset()
}

/// One line per click: what it hit, the marker, and what the order did.
pub(super) fn report_click(
    pixel: [u32; 2],
    ndc: [f32; 2],
    outcome: ClickOutcome,
    marker: Option<[f32; 3]>,
    ordered: Option<Result<OrderMove, String>>,
) {
    let what = match outcome {
        ClickOutcome::Agent(id) => format!("agent {id}"),
        ClickOutcome::Miss => "nothing".to_owned(),
        ClickOutcome::Walk { dest, order } => format!(
            "walk to ({}, {}) plane {}, {order:?}, marker at {marker:?}",
            dest.x, dest.y, dest.plane,
        ),
    };
    let order = match ordered {
        None => String::new(),
        Some(Ok(order)) => format!(
            "; order_move {:?}, CtoS 62 {}",
            order.outcome,
            if order.send.is_some() {
                "to send (offline: not sent)"
            } else {
                "dropped"
            }
        ),
        Some(Err(why)) => format!("; no order: {why}"),
    };
    eden_base::report(&format_args!(
        "click {pixel:?} (ndc {ndc:?}): {what}{order}"
    ));
}
