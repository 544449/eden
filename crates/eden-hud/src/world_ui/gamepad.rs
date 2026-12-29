//! The pad's buttons into the game: as in the client, a button acts as its
//! action's key, so here a pad action becomes a press of a key slot bound to
//! that action ([`KeyBinds::keys_for`]), which then takes the keyboard's own
//! route (`MapView::game_keyboard`: the game layer, the view's actions, the
//! walk); an action no key carries goes straight to [`WorldUi::key_action`].
//! The bindings, tap / hold and LT / RT sets are [`GamepadBinds`]
//! (`eden_client::keybinds::gamepad`).
//!
//! The gamepad-only codes `0x12a..=0x13d` have no key; what they do is
//! [`WorldUi::pad_only`]. Cursor mode
//! (`0x13d`) runs the virtual cursor ([`Cursor`]) into this frame's
//! pointer input ([`WorldUi::gamepad_pointer`]); A clicks with it, and held
//! still it right-clicks a frame ([`HOLD_RIGHT_CLICK`]).
//!
//! **Not wired:** the UI-first actions (on A / B / D-pad) are declined, so
//! those buttons fall to their bindings; the gamepad-only arms
//! [`WorldUi::pad_only`] lists as absent.
//!
//! Eden-original glue; the rules it applies are the
//! modules' named above.

use std::ops::RangeInclusive;
use std::time::{Duration, Instant};

use eden_client::keybinds::gamepad::cursor::{Cursor, CursorHost, CursorParams, Flick};
use eden_client::keybinds::gamepad::input_guide::{self, GuideRow};
use eden_client::keybinds::gamepad::{GamepadBinds, PadAction};
use eden_client::keybinds::{KeyAction, KeyBinds};
use eden_platform::GameKeyboard;
use eden_platform::gamepad::{Axis, PadEvent};
use eden_ui::game::widgets::scroll_bar::WHEEL_DETENT;
use eden_ui::game::{MouseButton, Resources, Tree};

use super::WorldUi;

/// The source of the stick's scroll events ([`WorldUi::gamepad_pointer`]):
/// winit names a mouse's `Unknown` on every system Eden runs on.
pub const SCROLL_SOURCE: egui::MouseWheelSource = egui::MouseWheelSource::Wheel;

/// The gamepad-only codes: past the keyboard's range.
const PAD_ONLY: RangeInclusive<u16> = 0x12a..=0x13d;
/// B: back (hide the world map, clear the target, drop a bundle, close UI).
const PAD_BACK: u16 = 0x12e;
/// Start: toggles the start menu.
const PAD_START_MENU: u16 = 0x12f;
/// RT + D-down: the Inventory (as `I`).
const PAD_INVENTORY: u16 = 0x136;
/// D-right: the gamepad's always-on cursor toggle.
const PAD_CURSOR_TOGGLE: u16 = 0x13d;
/// `0x130`: the name bits' toggle (`NameFilter::toggle_all`).
const PAD_NAMES: u16 = 0x130;
/// `0x13b` / `0x13c`: the next / previous weapon set (`WeaponHost::cycle`).
const PAD_NEXT_SET: u16 = 0x13b;
/// See [`PAD_NEXT_SET`].
const PAD_PREV_SET: u16 = 0x13c;
/// `0x12c`: the foe cycle (`Targeting::pad`).
const PAD_FOE_CYCLE: u16 = 0x12c;
/// `0x131` / `0x132`: select the next / previous agent on screen.
pub(super) const PAD_NEXT_ON_SCREEN: u16 = 0x131;
/// See [`PAD_NEXT_ON_SCREEN`].
pub(super) const PAD_PREV_ON_SCREEN: u16 = 0x132;
/// `0x135`: the party window's context offer (`super::party_context`).
const PAD_PARTY_CONTEXT: u16 = 0x135;
/// The world map toggle (Back's set-0 code), B's first try.
const WORLD_MAP_TOGGLE: KeyAction = KeyAction(0x8c);
/// Button A's bit index (`eden_platform::gamepad::button::A`).
const BUTTON_A: u8 = 1;
/// A held this long without the cursor moving is a right click too
/// (GWToolbox's `GamepadModule`: `> 500` ms), for the context menus. The
/// client has none, so its own press and release stay as they are.
const HOLD_RIGHT_CLICK: Duration = Duration::from_millis(500);
/// The cursor's max speed, px per ms, while pref `0x29` is unset.
const CURSOR_SPEED_DEFAULT: f32 = 1.0;

/// The pad side of the world UI.
#[derive(Debug, Default)]
pub(crate) struct GamepadHost {
    binds: GamepadBinds,
    /// The left and right sticks, as the last axis events left them.
    sticks: [[f32; 2]; 2],
    /// The last tick, for the tap / hold timer.
    ticked: Option<Instant>,
    /// Cursor mode's virtual cursor, `None` when off.
    cursor: Option<Cursor>,
    /// A went down in cursor mode: its release is the click's too.
    cursor_press: bool,
    /// When that press began, until the cursor moves, A is released or the
    /// hold has made its right click.
    hold: Option<Instant>,
    /// The cursor's clicks for the next frame's pointer input.
    clicks: Vec<egui::Event>,
    /// The last cursor frame, for its `dt`.
    pointed: Option<Instant>,
    /// Keyless pad actions for the map view's routes.
    view: Vec<PadAction>,
    /// The pad is the input: a button down or a stick moved it on, a
    /// keyboard key (see [`PAD_KEEPS_INPUT`]) or the pad's loss turns it off.
    active: bool,
    /// The pad's last button or stick event.
    pad_input: Option<Instant>,
}

/// A keyboard key (down or up) turns the pad off as the input only when the
/// pad's last input is at least this old.
const PAD_KEEPS_INPUT: Duration = Duration::from_millis(2000);

impl GamepadHost {
    /// The pad's tables from the binds ([`KeyBinds::pad`]: the client's,
    /// with Eden's rebinds).
    pub(crate) const fn set_pad(&mut self, sets: &eden_client::keybinds::gamepad::PadSets) {
        self.binds.set_sets(*sets);
    }

    /// The sticks (left, right), for the walk / camera. Zero in cursor mode,
    /// where the sticks drive the cursor.
    pub(crate) const fn sticks(&self) -> [[f32; 2]; 2] {
        if self.cursor.is_some() {
            [[0.0; 2]; 2]
        } else {
            self.sticks
        }
    }

    /// The client's gamepad mode: on with cursor mode, off without it.
    pub(crate) const fn gamepad_mode(&self) -> bool {
        self.cursor.is_some()
    }

    /// The pad is the input.
    pub(crate) const fn pad_active(&self) -> bool {
        self.active
    }

    /// A keyboard key went down or up at `now`: the pad is no longer the
    /// input, unless the pad was used less than [`PAD_KEEPS_INPUT`] ago.
    pub(crate) fn keyboard_used(&mut self, now: Instant) {
        if self
            .pad_input
            .is_none_or(|t| now.duration_since(t) >= PAD_KEEPS_INPUT)
        {
            self.active = false;
        }
    }

    /// The input guide's rows for `context`: the rows the held modifier
    /// shows while the pad is the input, else none.
    pub(crate) fn guide_rows(&self, context: u8) -> Vec<GuideRow> {
        if !self.active {
            return Vec::new();
        }
        let held = u8::try_from(self.binds.active_set()).unwrap_or(0);
        (0..)
            .map_while(|i| input_guide::definition(i, context, held))
            .take(eden_ui::game::input_guide::MAX_ROWS)
            .collect()
    }

    /// The gamepad's always-on cursor toggle: cursor mode on (the cursor at the
    /// centre until the first frame sizes it) or off.
    fn toggle_cursor(&mut self) {
        if let Some(cursor) = self.cursor.take() {
            if self.cursor_press {
                self.clicks
                    .push(click(cursor.pos, egui::PointerButton::Primary, false));
            }
            self.hold = None;
        } else {
            self.cursor = Some(Cursor::new(
                [-1.0, -1.0],
                cursor_params(CURSOR_SPEED_DEFAULT),
            ));
            self.cursor_press = false;
        }
        self.pointed = None;
    }

    /// Cursor mode's A: the cursor's click, nothing else.
    /// `true` when taken.
    fn cursor_button(&mut self, button: u8, down: bool) -> bool {
        if button != BUTTON_A {
            return false;
        }
        let Some(cursor) = self.cursor.as_ref() else {
            // A release after cursor mode ended still ends its click.
            return !down && std::mem::take(&mut self.cursor_press);
        };
        if !down && !self.cursor_press {
            return false;
        }
        self.cursor_press = down;
        self.hold = down.then(Instant::now);
        self.clicks
            .push(click(cursor.pos, egui::PointerButton::Primary, down));
        true
    }

    /// One cursor frame of A's hold ([`HOLD_RIGHT_CLICK`]): `moved`, the
    /// cursor moved; `allowed`, a right click may be made now.
    fn hold_tick(&mut self, now: Instant, moved: bool, allowed: bool) {
        if moved {
            self.hold = None;
        }
        let due = self
            .hold
            .is_some_and(|from| now.duration_since(from) > HOLD_RIGHT_CLICK);
        if !due {
            return;
        }
        self.hold = None;
        if let Some(cursor) = self.cursor.as_ref().filter(|_| allowed) {
            self.clicks.extend(
                [true, false].map(|down| click(cursor.pos, egui::PointerButton::Secondary, down)),
            );
        }
    }
}

/// The cursor's `button` at `pos`. A second click within egui's double-click
/// time is its double click (the client's is 400 ms; egui's own rule applies).
fn click(pos: [f32; 2], button: egui::PointerButton, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos: egui::pos2(pos[0], pos[1]),
        button,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

/// The cursor's settings: pref `0x29`'s `(pref − 1) / 100` px per ms,
/// no ramp, no dead zone of its own (the platform's stick dead zone applies).
fn cursor_params(max_speed: f32) -> CursorParams {
    CursorParams {
        max_speed,
        accel: 0.0,
        dead_zone: [0.0, 0.0],
    }
}

/// Pref `0x29`'s value as the cursor's max speed.
fn cursor_speed(pref: u32) -> f32 {
    if pref == 0 {
        return CURSOR_SPEED_DEFAULT;
    }
    #[allow(clippy::cast_precision_loss, reason = "a slider value")]
    let speed = pref.saturating_sub(1) as f32 / 100.0;
    speed
}

/// Eden's frames offer no cursor anchors yet: a flick and a snap land
/// nowhere.
struct NoAnchors;

impl CursorHost for NoAnchors {
    fn flick(&mut self, _dir: Flick) -> bool {
        false
    }

    fn snap(&mut self) -> Option<[f32; 2]> {
        None
    }
}

/// `action` as a press (or release) of the lowest key slot bound to it.
fn key_event(binds: &KeyBinds, action: KeyAction, pressed: bool) -> Option<GameKeyboard> {
    let slot = binds.keys_for(action).next()?;
    let ui_key = slot.code();
    let key = egui::Key::ALL
        .iter()
        .copied()
        .find(|&k| eden_platform::keys::ui_key_from_egui(k) == ui_key);
    Some(GameKeyboard::Key {
        key,
        ui_key,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    })
}

/// `actions` as key events through `binds`.
fn key_events(binds: Option<&KeyBinds>, actions: Vec<PadAction>) -> Vec<GameKeyboard> {
    let Some(binds) = binds else {
        return Vec::new();
    };
    actions
        .into_iter()
        .filter_map(|a| {
            let (action, pressed) = match a {
                PadAction::Down(action) => (action, true),
                PadAction::Up(action) => (action, false),
            };
            let event = key_event(binds, action, pressed);
            if event.is_none() {
                tracing::debug!(
                    action = action.0,
                    pressed,
                    "gamepad: no key is bound to the action; nothing gets it"
                );
            }
            event
        })
        .collect()
}

/// Whether `action` is gamepad-only (no key slot can carry it).
fn pad_only_code(action: PadAction) -> Option<(u16, bool)> {
    let (KeyAction(code), down) = match action {
        PadAction::Down(a) => (a, true),
        PadAction::Up(a) => (a, false),
    };
    PAD_ONLY.contains(&code).then_some((code, down))
}

impl WorldUi {
    /// The input guide's rows for `context` ([`GamepadHost::guide_rows`]).
    pub fn pad_guide_rows(&self, context: u8) -> Vec<GuideRow> {
        self.gamepad.guide_rows(context)
    }

    /// A keyboard key went down or up ([`GamepadHost::keyboard_used`]).
    pub fn keyboard_used(&mut self) {
        self.gamepad.keyboard_used(Instant::now());
    }

    /// What the pads did this frame (`SurfaceHandler::gamepad`): the key
    /// events the host feeds back through `MapView::game_keyboard`.
    pub fn gamepad_keys(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        events: &[PadEvent],
    ) -> Vec<GameKeyboard> {
        let mut actions = Vec::new();
        for event in events {
            match *event {
                PadEvent::Button { button, down, .. } => {
                    self.gamepad.active |= down;
                    self.gamepad.pad_input = Some(Instant::now());
                    if self.gamepad.cursor_button(button, down) {
                        continue;
                    }
                    // The UI-first actions (no Eden frame takes one yet).
                    let mut decline = |_: u8| false;
                    actions.extend(if down {
                        self.gamepad.binds.down(button, &mut decline)
                    } else {
                        self.gamepad.binds.up(button)
                    });
                }
                PadEvent::Axis { axis, value, .. } => match axis {
                    Axis::LeftStick | Axis::RightStick => {
                        self.gamepad.active |= value.iter().any(|&v| v != 0.0);
                        self.gamepad.pad_input = Some(Instant::now());
                        let stick = usize::from(matches!(axis, Axis::RightStick));
                        if let Some(s) = self.gamepad.sticks.get_mut(stick) {
                            *s = value;
                        }
                    }
                    // The triggers are buttons 9 / 10 (the modifiers).
                    Axis::LeftTrigger | Axis::RightTrigger => {}
                },
                PadEvent::Disconnected { .. } => {
                    self.gamepad.active = false;
                    actions.extend(self.gamepad.binds.release_all());
                    self.gamepad.sticks = [[0.0; 2]; 2];
                    self.gamepad.cursor_button(BUTTON_A, false);
                }
                PadEvent::Connected { .. } => {}
            }
        }
        self.route_pad_actions(tree, res, actions)
    }

    /// One frame's tap / hold timer: the holds that became due, as key events.
    /// Pref flag `0x5d` (the modifiers toggle
    /// instead of hold) is fed here, each frame.
    pub fn gamepad_tick(&mut self, tree: &mut Tree, res: &mut Resources) -> Vec<GameKeyboard> {
        let toggle = self
            .options
            .prefs()
            .flag(eden_client::options::flag::GAMEPAD_MODIFIER_TOGGLE);
        self.gamepad.binds.set_toggle_mode(toggle);
        let now = Instant::now();
        let dt_ms = self.gamepad.ticked.map_or(0, |t| {
            u32::try_from(now.duration_since(t).as_millis()).unwrap_or(u32::MAX)
        });
        self.gamepad.ticked = Some(now);
        let actions = self.gamepad.binds.advance(dt_ms);
        self.route_pad_actions(tree, res, actions)
    }

    /// The gamepad-only codes to [`Self::pad_only`], an action a key is bound
    /// to as that key's press (the keyboard's route: the game layer, the view's
    /// actions, the walk), and one no key carries straight to
    /// [`Self::key_action`].
    fn route_pad_actions(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        actions: Vec<PadAction>,
    ) -> Vec<GameKeyboard> {
        let mut keys = Vec::new();
        let mut bound = Vec::new();
        for action in actions {
            match pad_only_code(action) {
                Some((code, true)) => keys.extend(self.pad_only(tree, res, code)),
                // These act on the press.
                Some((_, false)) => {}
                None if self.has_key(action) => bound.push(action),
                None => self.pad_action_direct(tree, action),
            }
        }
        keys.extend(key_events(self.binds.as_ref(), bound));
        keys
    }

    /// Whether a key slot carries `action`.
    fn has_key(&self, action: PadAction) -> bool {
        let (PadAction::Down(a) | PadAction::Up(a)) = action;
        self.binds
            .as_ref()
            .is_some_and(|b| b.keys_for(a).next().is_some())
    }

    /// An action no key carries, to [`Self::key_action`]: its press, not
    /// past a focused control or a modal dialog (no game key works
    /// then). A press it does not take, and every release, waits for
    /// the map view's own routes ([`Self::take_pad_view_actions`]: the walk,
    /// the maps, the logout dialog, Cancel Action), so the pad never needs a
    /// key bound.
    fn pad_action_direct(&mut self, tree: &mut Tree, action: PadAction) {
        if let PadAction::Down(KeyAction(code)) = action {
            if tree.key_focus().is_some() || tree.modal().is_some() {
                return;
            }
            if self.key_action(tree, code, false, false) {
                return;
            }
        }
        self.gamepad.view.push(action);
    }

    /// The pad actions with no key that the world UI left for the map view
    /// ([`Self::pad_action_direct`]), oldest first.
    pub fn take_pad_view_actions(&mut self) -> Vec<PadAction> {
        std::mem::take(&mut self.gamepad.view)
    }

    /// What a gamepad-only code does. Nothing while a cinematic plays, as with
    /// every game key. The key events it returns go the keyboard's way.
    ///
    /// `0x12a` / `0x12b` / `0x133` / `0x134` / `0x137..=0x13a` do nothing; `0x130`
    /// toggles the names; `0x13b` / `0x13c` cycle the weapon sets. `0x12c` /
    /// `0x131` / `0x132`: targeting (`pad_target`). Not built: `0x12d` (the
    /// camera's focus-target toggle). `0x135`: the party offer
    /// (`party_context_key`).
    pub(super) fn pad_only(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        code: u16,
    ) -> Vec<GameKeyboard> {
        if self.cinematic_playing() {
            return Vec::new();
        }
        match code {
            PAD_CURSOR_TOGGLE => self.gamepad.toggle_cursor(),
            PAD_START_MENU => {
                let dragging = self
                    .options
                    .prefs()
                    .flag(eden_client::options::flag::START_MENU_DRAGGING);
                self.start_menu
                    .toggle(tree, res, self.binds.as_ref(), dragging);
            }
            PAD_INVENTORY => {
                self.key_action(
                    tree,
                    eden_feeds::inventory_feed::TOGGLE_INVENTORY,
                    false,
                    false,
                );
            }
            PAD_BACK => return self.pad_back(tree, res),
            PAD_NAMES => self.filter.toggle_all(),
            PAD_PARTY_CONTEXT => self.party_context_key(),
            PAD_FOE_CYCLE => self.pad_target(super::targeting::PadCycle::FoeCycle),
            PAD_NEXT_ON_SCREEN => self.pad_target(super::targeting::PadCycle::NextOnScreen),
            PAD_PREV_ON_SCREEN => self.pad_target(super::targeting::PadCycle::PrevOnScreen),
            PAD_NEXT_SET => {
                self.hud.cycle_weapon_set(true);
            }
            super::proximity::PAD_ACTIVATE => self.proximity_activate(),
            super::proximity::PAD_NEXT => self.proximity_next(),
            PAD_PREV_SET => {
                self.hud.cycle_weapon_set(false);
            }
            _ => tracing::debug!(code, "gamepad: no arm for this gamepad-only action"),
        }
        Vec::new()
    }

    /// The pad's targeting (`super::targeting::Targeting::pad`): the agent found
    /// is selected as a key's target is; none clears.
    fn pad_target(&mut self, cycle: super::targeting::PadCycle) {
        let map = self.name_context.map.unwrap_or(super::VIEWER_MAP);
        match self.targeting.pad(cycle, map, self.selected) {
            Some(super::targeting::Select::Agent(agent)) => {
                self.selections.push(agent);
                self.follow_target_key(agent);
            }
            Some(super::targeting::Select::Clear) => {
                if let Some(agent) = self.selected {
                    self.hud_deselect(agent);
                }
            }
            None => {}
        }
    }

    /// B's `0x12e`, the first try that applies (the order is assumed): the
    /// world map shown → hide it (its toggle key, the map view's); a target →
    /// the selection's reset; a held bundle → `CtoS 46`; then the close-UI key
    /// (`super::close_ui`), and when it closed nothing, a cancel action, sent
    /// as the key bound to Cancel Action (the view handles it).
    fn pad_back(&mut self, tree: &mut Tree, res: &mut Resources) -> Vec<GameKeyboard> {
        if self.world_map_opaque {
            return self.binds.as_ref().map_or_else(Vec::new, |binds| {
                [true, false]
                    .into_iter()
                    .filter_map(|pressed| key_event(binds, WORLD_MAP_TOGGLE, pressed))
                    .collect()
            });
        }
        if let Some(agent) = self.selected {
            self.hud_deselect(agent);
        } else if !self.pad_drop_bundle() && !self.close_ui(tree, res, true) {
            return self.binds.as_ref().map_or_else(Vec::new, |binds| {
                [true, false]
                    .into_iter()
                    .filter_map(|pressed| {
                        key_event(binds, eden_client::keybinds::action::CANCEL_ACTION, pressed)
                    })
                    .collect()
            });
        }
        Vec::new()
    }

    /// Cursor mode, once a frame before the view's: the cursor's motion, the
    /// right stick's scroll and A's clicks into `input` — Eden's pointer path
    /// is egui's events. The speed is
    /// pref `0x29`'s.
    pub fn gamepad_pointer(&mut self, tree: &Tree, input: &mut egui::RawInput) {
        let now = Instant::now();
        let pref = self
            .options
            .prefs()
            .get(eden_client::options::PrefId::Value(
                eden_client::options::value::GAMEPAD_CURSOR_SPEED,
            ));
        let module = self.options.prefs().on(eden_client::options::PrefId::Eden(
            eden_client::options::EdenPref::GamepadModule,
        ));
        let pad = &mut self.gamepad;
        let dt_ms = pad
            .pointed
            .map_or(0.0, |t| now.duration_since(t).as_secs_f32() * 1000.0);
        pad.pointed = Some(now);
        let sticks = pad.sticks;
        let Some(cursor) = pad.cursor.as_mut() else {
            input.events.append(&mut pad.clicks);
            return;
        };
        let size = input
            .screen_rect
            .map_or([0.0; 2], |r| [r.width(), r.height()]);
        if cursor.pos[0] < 0.0 {
            cursor.pos = [size[0] * 0.5, size[1] * 0.5];
            input.events.push(egui::Event::PointerMoved(egui::pos2(
                cursor.pos[0],
                cursor.pos[1],
            )));
        }
        cursor.set_params(cursor_params(cursor_speed(pref)));
        let step = cursor.update(dt_ms, sticks, size, None, &mut NoAnchors);
        if let Some([x, y]) = step.moved {
            input
                .events
                .push(egui::Event::PointerMoved(egui::pos2(x, y)));
        }
        // Assumed: the stick up scrolls up (egui's `+y` moves the content down,
        // as a wheel turned up).
        if let Some([x, y]) = step.scroll {
            input.events.push(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: egui::vec2(x / WHEEL_DETENT, y / WHEEL_DETENT),
                phase: egui::TouchPhase::Move,
                source: SCROLL_SOURCE,
                modifiers: egui::Modifiers::NONE,
            });
        }
        // Not on the game view: it has no context menu, and both buttons down
        // there would walk.
        let on_world = tree.world_held() & (1 << MouseButton::Primary.index()) != 0;
        pad.hold_tick(now, step.moved.is_some(), module && !on_world);
        input.events.append(&mut pad.clicks);
    }
}

#[cfg(test)]
mod tests {
    use eden_client::keybinds::gamepad::{HOLD_MS, PadAction};
    use eden_client::keybinds::{KeyAction, KeyBinds, KeySlot};

    /// D-pad up and the left trigger (`eden_platform::gamepad::button`).
    const D_UP: u8 = 15;
    /// See [`D_UP`].
    const LT: u8 = 9;
    /// See [`D_UP`].
    const BACK: u8 = 6;

    /// A pad action becomes a press of the lowest
    /// key bound to it, with its egui key; an unbound action gets none.
    /// Catches the wrong slot, or a press for an unbound action.
    #[test]
    fn a_pad_action_presses_the_key_bound_to_it() {
        let mut binds = KeyBinds::unbound();
        let r = KeySlot::new(0x52).expect("R");
        binds.set(r, 0xb7);
        let events = super::key_events(
            Some(&binds),
            vec![
                PadAction::Down(KeyAction(0xb7)),
                PadAction::Up(KeyAction(0xb7)),
                PadAction::Down(KeyAction(0x13d)),
            ],
        );
        assert_eq!(events.len(), 2, "the unbound 0x13d gets nothing");
        let eden_platform::GameKeyboard::Key {
            ui_key, pressed, ..
        } = events[0]
        else {
            panic!("a key event");
        };
        assert_eq!((ui_key, pressed), (0x52, true));
    }

    /// LT + D-up held opens the minion list (`0xfd`) with no key bound to
    /// `0xfd`: the action goes straight to `key_action`; its
    /// release does nothing. Fails when only a key slot's press carries it
    /// (`route_pad_actions` without the direct arm).
    #[test]
    fn a_pad_action_with_no_key_reaches_its_handler() {
        let mut tree = eden_ui::game::test_support::tree([1280, 800]);
        let mut res = eden_ui::game::test_support::resources();
        let mut ui = super::WorldUi::default();
        ui.set_binds(KeyBinds::unbound());
        let mut no_ui = |_: u8| false;
        let lt = ui.gamepad.binds.down(LT, &mut no_ui);
        let none = Vec::<eden_platform::GameKeyboard>::new;
        assert_eq!(ui.route_pad_actions(&mut tree, &mut res, lt), none());
        let pressed = ui.gamepad.binds.down(D_UP, &mut no_ui);
        assert_eq!(ui.route_pad_actions(&mut tree, &mut res, pressed), none());
        let held = ui.gamepad.binds.advance(HOLD_MS);
        assert!(held.contains(&PadAction::Down(KeyAction(0xfd))), "{held:?}");
        let keys = ui.route_pad_actions(&mut tree, &mut res, held);
        assert!(keys.is_empty(), "no key carries it");
        assert!(ui.hud.minions.is_open());
        let released = ui.gamepad.binds.up(D_UP);
        let _ = ui.route_pad_actions(&mut tree, &mut res, released);
        assert!(ui.hud.minions.is_open(), "the release toggles nothing");
    }

    /// Back (`0x8c`, the world map) with no key bound: the world UI does not
    /// take it, so its press and release wait for the map view's routes
    /// (`MapView::pad_view_actions`), once. Fails when a keyless action the
    /// world UI does not take is dropped (toggling the map needing a key).
    #[test]
    fn a_keyless_action_the_world_ui_leaves_goes_to_the_map_view() {
        let mut tree = eden_ui::game::test_support::tree([1280, 800]);
        let mut res = eden_ui::game::test_support::resources();
        let mut ui = super::WorldUi::default();
        ui.set_binds(KeyBinds::unbound());
        let mut no_ui = |_: u8| false;
        let down = ui.gamepad.binds.down(BACK, &mut no_ui);
        let none = Vec::<eden_platform::GameKeyboard>::new;
        assert_eq!(ui.route_pad_actions(&mut tree, &mut res, down), none());
        let up = ui.gamepad.binds.up(BACK);
        assert_eq!(ui.route_pad_actions(&mut tree, &mut res, up), none());
        assert_eq!(
            ui.take_pad_view_actions(),
            [
                PadAction::Down(KeyAction(0x8c)),
                PadAction::Up(KeyAction(0x8c))
            ]
        );
        assert!(ui.take_pad_view_actions().is_empty(), "taken once");
    }

    /// `0x12a..=0x13d` are gamepad-only, a keyboard code is not. Catches
    /// `0x13d` routed to a key slot, or `0xb7` to `pad_only`.
    #[test]
    fn gamepad_only_codes_take_their_own_arms() {
        assert_eq!(
            super::pad_only_code(PadAction::Down(KeyAction(0x13d))),
            Some((0x13d, true))
        );
        assert_eq!(
            super::pad_only_code(PadAction::Up(KeyAction(0x12a))),
            Some((0x12a, false))
        );
        assert_eq!(super::pad_only_code(PadAction::Down(KeyAction(0xb7))), None);
        assert_eq!(
            super::pad_only_code(PadAction::Down(KeyAction(0x13e))),
            None
        );
    }

    /// Cursor mode takes A as the cursor's click (press and
    /// release at the cursor), hides the sticks from the walk / camera, and
    /// gives A back when it ends. Catches A falling to its binding in cursor
    /// mode, or the sticks reaching the walk.
    #[test]
    fn cursor_mode_takes_a_and_the_sticks() {
        let mut host = super::GamepadHost {
            sticks: [[0.5, 0.0], [0.0, 1.0]],
            ..super::GamepadHost::default()
        };
        assert!(
            !host.cursor_button(super::BUTTON_A, true),
            "no cursor: A is A"
        );
        host.toggle_cursor();
        assert_eq!(host.sticks(), [[0.0; 2]; 2]);
        assert!(host.cursor_button(super::BUTTON_A, true));
        assert!(!host.cursor_button(2, true), "B is not the click");
        assert!(host.cursor_button(super::BUTTON_A, false));
        assert_eq!(host.clicks.len(), 2);
        host.toggle_cursor();
        assert_eq!(host.sticks(), [[0.5, 0.0], [0.0, 1.0]]);
        assert!(!host.cursor_button(super::BUTTON_A, true));
    }

    /// The input guide shows only while the pad is the input: a keyboard
    /// key 2 s or more after the pad's last input empties it, sooner it does
    /// not. Fails on rows with the pad idle.
    #[test]
    fn the_input_guide_follows_the_pad_as_the_input() {
        use eden_client::keybinds::gamepad::input_guide::WORLD_MAP;
        use std::time::{Duration, Instant};
        let mut host = super::GamepadHost::default();
        assert!(host.guide_rows(WORLD_MAP).is_empty(), "the pad idle: none");
        let t0 = Instant::now();
        host.active = true;
        host.pad_input = Some(t0);
        let rows = host.guide_rows(WORLD_MAP);
        assert_eq!(
            rows.iter().map(|r| (r.button, r.text)).collect::<Vec<_>>(),
            [(8, 0x1_36df)]
        );
        host.keyboard_used(t0 + Duration::from_millis(1999));
        assert!(host.active, "the pad used under 2 s ago stays the input");
        host.keyboard_used(t0 + Duration::from_millis(2000));
        assert!(!host.active);
        assert_eq!(
            host.guide_rows(WORLD_MAP),
            Vec::<eden_client::keybinds::gamepad::input_guide::GuideRow>::new()
        );
    }

    /// A held still past the hold time right-clicks once, at the cursor, and
    /// its release is still the left button's. Catches a right click early,
    /// twice, after the cursor moved or A was released, or where none is
    /// allowed.
    #[test]
    fn a_held_still_right_clicks_once() {
        use std::time::{Duration, Instant};
        let held = || {
            let mut host = super::GamepadHost::default();
            host.toggle_cursor();
            assert!(host.cursor_button(super::BUTTON_A, true));
            host.clicks.clear();
            host
        };
        let buttons = |host: &mut super::GamepadHost| {
            std::mem::take(&mut host.clicks)
                .into_iter()
                .map(|e| match e {
                    egui::Event::PointerButton {
                        button, pressed, ..
                    } => (button, pressed),
                    e => panic!("a button, not {e:?}"),
                })
                .collect::<Vec<_>>()
        };
        let right = egui::PointerButton::Secondary;
        let late = || Instant::now() + super::HOLD_RIGHT_CLICK + Duration::from_millis(1);

        let mut host = held();
        host.hold_tick(Instant::now(), false, true);
        assert_eq!(buttons(&mut host), [], "not yet");
        host.hold_tick(late(), false, true);
        host.hold_tick(late(), false, true);
        assert_eq!(buttons(&mut host), [(right, true), (right, false)]);
        assert!(host.cursor_button(super::BUTTON_A, false));
        let left = egui::PointerButton::Primary;
        assert_eq!(buttons(&mut host), [(left, false)]);

        let mut host = held();
        host.hold_tick(Instant::now(), true, true);
        host.hold_tick(late(), false, true);
        assert_eq!(buttons(&mut host), [], "the cursor moved");

        let mut host = held();
        host.hold_tick(late(), false, false);
        assert_eq!(buttons(&mut host), [], "not allowed");

        let mut host = held();
        host.cursor_button(super::BUTTON_A, false);
        host.clicks.clear();
        host.hold_tick(late(), false, true);
        assert_eq!(buttons(&mut host), [], "released");
    }

    /// Pref `0x29` → `(pref − 1) / 100` px per ms; unset
    /// → Eden's default. Catches the pref taken as the speed itself.
    #[test]
    fn cursor_speed_follows_pref_0x29() {
        assert!((super::cursor_speed(101) - 1.0).abs() < 1e-6);
        assert!((super::cursor_speed(51) - 0.5).abs() < 1e-6);
        assert!((super::cursor_speed(0) - super::CURSOR_SPEED_DEFAULT).abs() < 1e-6);
    }
}
