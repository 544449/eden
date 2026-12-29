//! The map view's keyboard: who holds it, and where a key
//! goes — the game layer (the logout dialog's Esc and Enter), the view's own
//! hotkeys, a bound view action (the logout dialog's `0x87`), or the walk
//! (`agent_view`). Split out of `map_view.rs`.
//!
//! The binds are the view's one table (`agent_view::input::key_binds`: the
//! client's defaults read from its executable, then Eden's local file), so
//! the walk and the view follow the same config.
//!
//! **A key the walk took stays the walk's** (else, with W held and then a
//! click on the chat's edit, the player walks on after W comes up). The key
//! system makes one key object per key on its
//! first press and drops a later press while it exists; its key-up gives
//! the release to the frames linked at the press. So the OS auto-repeats of a
//! held W, and its release, go to the game frame (the walk's key-up) even after
//! the focus moved to an edit. Given to the game layer, the focused edit would
//! take the repeat as a press and so own the release.
//!
//! **Ctrl+Shift+F goes ahead of the game layer**: the GM key
//! registration has priority, so it beats both the focused control and F's
//! bound `TargetSelf` (`0xa0`), which the world UI took first. Eden's local
//! unlock stands for the GM right.
//!
//! **So does Ctrl+Shift+H** (`crate::hide_ui`): the
//! root's registration of the binds' chord toggles the interface even while the
//! chat's edit has the focus, and not under a modal dialog.
//!
//! Eden-original.

use std::collections::BTreeSet;

use eden_client::keybinds::game_keys::{DEBUG_CAMERA_KEY, is_debug_vertical_key};
use eden_client::keybinds::gamepad::PadAction;
use eden_client::keybinds::{HideUiKey, KeyBinds, KeySlot, action};

use super::MapView;
use crate::ui_demo::overlay::GameOverlay;

/// The view's own keys pressed while the walk held the keyboard
/// ([`eden_platform::SurfaceHandler::keyboard_captured`]): egui never saw
/// them, so they wait here for the frame. Also the keys whose first press
/// the walk took, by key code: their repeats and release follow.
#[derive(Debug, Default)]
pub(super) struct ViewHotkeys {
    /// The triage chord ([`crate::triage::is_hotkey`]).
    pub(super) triage: bool,
    /// Escape (cancels the triage aim).
    pub(super) escape: bool,
    /// The walk's held keys (the client's key objects linked to the game
    /// frame).
    walk: BTreeSet<u8>,
}

impl ViewHotkeys {
    /// Whether `ui_key`'s event belongs to the walk because the walk took
    /// its first press: a repeat while it is held, its release (which ends
    /// the hold). A first press starts over.
    fn walk_owns(&mut self, ui_key: u8, pressed: bool, repeat: bool) -> bool {
        if !pressed {
            self.walk.remove(&ui_key)
        } else if repeat {
            self.walk.contains(&ui_key)
        } else {
            self.walk.remove(&ui_key);
            false
        }
    }
}

impl MapView {
    /// `keyboard_captured`: the walk holds the keyboard while the agents
    /// have a local player and the free camera is off (`agent_view::input::walks`),
    /// unless an egui text box has focus. The fly camera's keys then fly
    /// nothing.
    pub(super) fn walk_holds_keyboard(&self) -> bool {
        !self.ctx.egui_wants_keyboard_input()
            && crate::agent_view::input::walks(self.content.as_ref())
    }

    /// `game_keyboard`: where [`route_held`] sends the key.
    pub(super) fn held_key(&mut self, event: &eden_platform::GameKeyboard) {
        let &eden_platform::GameKeyboard::Key {
            ui_key,
            pressed,
            repeat,
            modifiers,
            ..
        } = event
        else {
            return;
        };
        // The free camera's lock went with the Dev window.
        let unlocked = true;
        let observing = crate::agent_view::input::observes(self.content.as_ref());
        let held = if self.hotkeys.walk_owns(ui_key, pressed, repeat) {
            Held::Walk
        } else if pressed
            && !repeat
            && unlocked
            && is_free_camera_toggle(ui_key, modifiers)
            && crate::agent_view::input::walks(self.content.as_ref())
        {
            Held::FreeCamera
        } else if !self.game_holds_keyboard()
            && (crate::agent_view::input::free_camera_owns(self.content.as_ref(), ui_key, pressed)
                || pressed
                    && is_debug_vertical_key(ui_key)
                    && observing
                    && !self.overlay.as_ref().is_some_and(GameOverlay::modal))
        {
            // Space / Ctrl in the free camera, or observing, where they start
            // it, no game control focused: no Interact, no alert (OURS).
            Held::Walk
        } else {
            route_held(self.overlay.as_mut(), &self.binds, event)
        };
        if pressed && !repeat && matches!(held, Held::Walk | Held::FreeCamera) {
            self.hotkeys.walk.insert(ui_key);
        }
        // Observing, a key that is not the free camera's makes a chord of a
        // held Ctrl, and a focused edit's keys start no camera.
        let typed = observing && self.game_holds_keyboard();
        if observing && pressed && !repeat && (typed || held != Held::Walk) {
            crate::agent_view::input::observer_chord(self.content.as_ref());
        }
        match held {
            Held::Ui | Held::Nowhere => {}
            Held::Walk if typed && pressed => {}
            Held::HideUi => self.toggle_interface(),
            Held::FreeCamera => crate::agent_view::input::toggle_free_camera(self.content.as_ref()),
            Held::Triage => self.hotkeys.triage |= !repeat,
            Held::Escape => {
                self.hotkeys.escape |= !repeat;
                // Escape the game layer left goes on to the game frame's
                // binds: on Cancel Action (its default) the cancel action
                // (`eden_client::keybinds::GameKey::CancelAction`).
                if bound_to(
                    &self.binds,
                    ui_key,
                    eden_client::keybinds::action::CANCEL_ACTION,
                ) {
                    crate::agent_view::input::on_key(
                        self.content.as_ref(),
                        &self.binds,
                        ui_key,
                        pressed,
                        repeat,
                        unlocked,
                    );
                }
            }
            Held::LogoutDialog => self.open_logout_dialog(),
            Held::WorldMap => self.toggle_world_map(),
            Held::MissionMap => self.toggle_mission_map(),
            Held::Walk => crate::agent_view::input::on_key(
                self.content.as_ref(),
                &self.binds,
                ui_key,
                pressed,
                repeat,
                unlocked,
            ),
        }
    }

    /// A first press of `ui_key` that the binds route to the view itself
    /// rather than the walk: [`action::LOGOUT_DIALOG`] opens the dialog.
    fn view_action(&mut self, ui_key: u8) {
        if opens_logout(&self.binds, ui_key) {
            self.open_logout_dialog();
        }
        if bound_to(&self.binds, ui_key, crate::maps_hud::world::OPEN_WORLD_MAP) {
            self.toggle_world_map();
        }
        if bound_to(
            &self.binds,
            ui_key,
            crate::maps_hud::mission::OPEN_MISSION_MAP,
        ) {
            self.toggle_mission_map();
        }
    }

    /// The pad actions no key carries that the world UI did not take
    /// (`WorldUi::take_pad_view_actions`): the routes [`route_held`] gives a
    /// key by its action — the logout dialog, the world and mission maps,
    /// then the walk and Cancel Action — for the action itself.
    pub(crate) fn pad_view_actions(&mut self) {
        let actions = self
            .world_ui(|ui, _, _| ui.take_pad_view_actions())
            .unwrap_or_default();
        // The world map's input guide (context 2) follows the pad.
        let guide = self
            .world_ui(|ui, _, _| {
                ui.pad_guide_rows(eden_client::keybinds::gamepad::input_guide::WORLD_MAP)
            })
            .unwrap_or_default();
        self.maps_hud.set_pad_guide(guide);
        for a in actions {
            match pad_route(a) {
                Held::LogoutDialog => self.open_logout_dialog(),
                Held::WorldMap => self.toggle_world_map(),
                Held::MissionMap => self.toggle_mission_map(),
                Held::Walk => {
                    let (PadAction::Down(action) | PadAction::Up(action)) = a;
                    crate::agent_view::input::on_pad_action(
                        self.content.as_ref(),
                        &self.binds,
                        action,
                        matches!(a, PadAction::Down(_)),
                    );
                }
                _ => {}
            }
        }
    }

    /// The same for keys egui got (the walk did not hold the keyboard):
    /// each first press, by egui's position name where it has one
    /// (`eden_platform::keys::ui_key_from_egui`).
    pub(super) fn view_actions_from(&mut self, input: &egui::RawInput) {
        let pressed: Vec<u8> = input
            .events
            .iter()
            .filter_map(|event| match *event {
                egui::Event::Key {
                    key,
                    physical_key,
                    pressed: true,
                    repeat: false,
                    ..
                } => Some(eden_platform::keys::ui_key_from_egui(
                    physical_key.unwrap_or(key),
                )),
                _ => None,
            })
            .collect();
        for ui_key in pressed {
            self.view_action(ui_key);
        }
    }
}

/// The game layer's side of a held key: [`GameOverlay::game_key`].
trait UiKeys {
    /// Whether the game layer used `event`.
    fn game_key(&mut self, event: &eden_platform::GameKeyboard) -> bool;
    /// Whether a modal frame is up ([`GameOverlay::modal`]).
    fn modal(&self) -> bool;
}

impl UiKeys for GameOverlay {
    fn game_key(&mut self, event: &eden_platform::GameKeyboard) -> bool {
        Self::game_key(self, event)
    }

    fn modal(&self) -> bool {
        Self::modal(self)
    }
}

/// Where a key the walk held goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Held {
    /// The view's triage chord, Ctrl+Shift+F9 ([`crate::triage::is_hotkey`];
    /// Eden's dev tool, not the client's: ahead of everything).
    Triage,
    /// The interface toggle's first press (`crate::hide_ui`): ahead of the
    /// game layer's focused control, not under a modal.
    HideUi,
    /// The game layer used it.
    Ui,
    /// Escape the game layer left: cancels the triage aim.
    Escape,
    /// A first press bound to [`action::LOGOUT_DIALOG`].
    LogoutDialog,
    /// A first press bound to `OpenWorldMap` (`crate::maps_hud::world`).
    WorldMap,
    /// A first press bound to `OpenMissionMap` (`crate::maps_hud::mission`).
    MissionMap,
    /// The walk (`agent_view::input::on_key`), by key code.
    Walk,
    /// Ctrl+Shift+F with the free camera unlocked: the debug camera's
    /// toggle (`agent_view::input::toggle_free_camera`), ahead of the game layer.
    FreeCamera,
    /// A key event with no key (text, IME), or a press the UI left while a
    /// modal frame is up: no one gets it.
    Nowhere,
}

/// A held key in the client's order (the key-down):
/// the UI first — its cancel and default buttons' Esc and Enter win over the
/// game's bound actions — and one target per key; what it leaves goes to the view's
/// Escape, a bound view action, else the walk. **While a modal frame is up** (the
/// logout dialog) a press the UI left is dropped: every game registration lies
/// outside the topmost modal (a game candidate has no dispatch priority there). A
/// release follows its press (the tree keeps the owner; the walk gets the release
/// of a key it saw go down).
fn route_held(
    gw: Option<&mut impl UiKeys>,
    binds: &KeyBinds,
    event: &eden_platform::GameKeyboard,
) -> Held {
    let &eden_platform::GameKeyboard::Key {
        key,
        ui_key,
        pressed,
        repeat,
        modifiers,
    } = event
    else {
        return Held::Nowhere;
    };
    // Ctrl+Shift+F9 only: a plain F9 goes on to the game binds (`0xb8`).
    if pressed && crate::triage::is_hotkey(key, modifiers) {
        return Held::Triage;
    }
    let modal = gw.as_ref().is_some_and(|gw| gw.modal());
    match crate::hide_ui::key(binds.hide_ui(), ui_key, modifiers, pressed, repeat, modal) {
        Some(HideUiKey::Toggle) => return Held::HideUi,
        // Its repeat is nobody's.
        Some(HideUiKey::Dropped) => return Held::Nowhere,
        None => {}
    }
    if let Some(gw) = gw {
        if gw.game_key(event) {
            return Held::Ui;
        }
        if pressed && gw.modal() {
            return Held::Nowhere;
        }
    }
    if pressed && key == Some(egui::Key::Escape) {
        Held::Escape
    } else if pressed && !repeat && opens_logout(binds, ui_key) {
        Held::LogoutDialog
    } else if pressed && !repeat && bound_to(binds, ui_key, crate::maps_hud::world::OPEN_WORLD_MAP)
    {
        Held::WorldMap
    } else if pressed
        && !repeat
        && bound_to(binds, ui_key, crate::maps_hud::mission::OPEN_MISSION_MAP)
    {
        Held::MissionMap
    } else {
        Held::Walk
    }
}

/// [`route_held`]'s view routes for a pad action with no key (by the action,
/// not a key code): a press of the logout, world map or mission map action
/// opens it; any other press, and every release, goes to the walk (which
/// also takes Cancel Action); a map's release is nobody's.
fn pad_route(a: PadAction) -> Held {
    match a {
        PadAction::Down(action::LOGOUT_DIALOG) => Held::LogoutDialog,
        PadAction::Down(crate::maps_hud::world::OPEN_WORLD_MAP) => Held::WorldMap,
        PadAction::Down(crate::maps_hud::mission::OPEN_MISSION_MAP) => Held::MissionMap,
        PadAction::Up(
            action::LOGOUT_DIALOG
            | crate::maps_hud::world::OPEN_WORLD_MAP
            | crate::maps_hud::mission::OPEN_MISSION_MAP,
        ) => Held::Nowhere,
        PadAction::Down(_) | PadAction::Up(_) => Held::Walk,
    }
}

/// The GM toggle's key and meta state: F (key code 0x46) with exactly Ctrl
/// and Shift. The client counts left Control only (key code 1); the OS modifier
/// state here counts either (Eden's, OURS).
fn is_free_camera_toggle(ui_key: u8, modifiers: egui::Modifiers) -> bool {
    ui_key == DEBUG_CAMERA_KEY && modifiers.ctrl && modifiers.shift && !modifiers.alt
}

/// Whether `binds` route `ui_key` to `action`.
fn bound_to(binds: &KeyBinds, ui_key: u8, action: eden_client::keybinds::KeyAction) -> bool {
    KeySlot::new(ui_key).and_then(|slot| binds.action(slot)) == Some(action)
}

/// Whether `binds` route `ui_key` to the logout dialog's action (`0x87`).
fn opens_logout(binds: &KeyBinds, ui_key: u8) -> bool {
    KeySlot::new(ui_key).and_then(|slot| binds.action(slot)) == Some(action::LOGOUT_DIALOG)
}

#[cfg(test)]
mod tests {
    use eden_client::keybinds::{KeyBinds, KeySlot, action};

    use eden_platform::GameKeyboard;
    use eden_ui::game::{
        FaceHeights, KeyEvent, Modifiers, Resources, ScaleInputs, Tree, UiKey, UiScale,
        UiScaleLevel,
    };

    use super::{Held, UiKeys, route_held};
    use crate::ui_demo::Content;
    use crate::world_ui::{WorldRequest, WorldUi};

    /// The game's key codes for F12 and `CapsLock`.
    const F12: u8 = 0x2b;
    const CAPS_LOCK: u8 = 0x05;
    /// The game's key codes for Escape, Enter and W.
    const ESCAPE: u8 = 0x09;
    const ENTER: u8 = 0x14;
    const W: u8 = 0x57;

    /// The world's game layer on a synthetic tree (the overlay needs the
    /// archive): the tree's key order, its notifies to the content.
    struct World {
        ui: WorldUi,
        tree: Tree,
        res: Resources,
    }

    impl World {
        fn new() -> Self {
            let res = Resources::synthetic(FaceHeights {
                per_step: vec![12, 14, 16, 22, 26],
                base: 12,
            });
            let tree = Tree::new(UiScale::new(
                ScaleInputs::desktop(UiScaleLevel::Normal),
                &res.heights(0),
                [1280, 800],
            ));
            Self {
                ui: WorldUi::default(),
                tree,
                res,
            }
        }

        fn open_logout(&mut self) {
            self.ui.open_logout(&mut self.tree, &mut self.res, true);
        }
    }

    impl UiKeys for World {
        fn game_key(&mut self, event: &GameKeyboard) -> bool {
            let &GameKeyboard::Key {
                key: Some(key),
                pressed,
                repeat,
                ..
            } = event
            else {
                return false;
            };
            let key = match key {
                egui::Key::Escape => UiKey::Escape,
                egui::Key::Enter => UiKey::Enter,
                _ => return false,
            };
            let result = self.tree.key(KeyEvent {
                key,
                pressed,
                mods: Modifiers::default(),
                repeat,
            });
            for notify in result.notifies {
                self.ui.on_notify(&mut self.tree, &mut self.res, notify);
            }
            result.consumed
        }

        fn modal(&self) -> bool {
            self.tree.modal().is_some()
        }
    }

    /// While the logout dialog (a modal frame) is up, a press the UI leaves
    /// reaches no one — W does not walk and the bound F12 does nothing (no
    /// dispatch priority: game registrations lie outside the topmost modal) —
    /// while a release still goes to the walk, which saw its key go down
    /// before. Closed, W walks.
    ///
    /// Fails when the modal drop is missing: W walks through the dialog.
    #[test]
    fn a_modal_dialog_takes_the_walks_presses_but_not_its_releases() {
        let mut binds = KeyBinds::unbound();
        binds.set(KeySlot::new(F12).expect("a slot"), action::LOGOUT_DIALOG.0);
        let mut world = World::new();
        world.open_logout();
        assert!(world.tree.modal().is_some(), "the logout dialog is modal");
        let w = egui::Key::W;
        assert_eq!(route(&mut world, &binds, &held(w, W, true)), Held::Nowhere);
        assert_eq!(route(&mut world, &binds, &held(w, W, false)), Held::Walk);
        let f12 = held(egui::Key::F12, F12, true);
        assert_eq!(route(&mut world, &binds, &f12), Held::Nowhere);
        let escape = egui::Key::Escape;
        assert_eq!(
            route(&mut world, &binds, &held(escape, ESCAPE, true)),
            Held::Ui
        );
        assert!(world.tree.modal().is_none(), "closed");
        assert_eq!(route(&mut world, &binds, &held(w, W, true)), Held::Walk);
    }

    fn held(key: egui::Key, ui_key: u8, pressed: bool) -> GameKeyboard {
        GameKeyboard::Key {
            key: Some(key),
            ui_key,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn route(world: &mut World, binds: &KeyBinds, event: &GameKeyboard) -> Held {
        route_held(Some(world), binds, event)
    }

    /// While the walk held the keyboard, Esc and
    /// Enter never reached the logout dialog. The UI takes them first,
    /// with their releases, and the walk never sees
    /// them.
    #[test]
    fn escape_and_enter_reach_the_logout_dialog_while_the_walk_holds_the_keyboard() {
        let binds = KeyBinds::unbound();
        let mut world = World::new();
        world.open_logout();
        let escape = egui::Key::Escape;
        assert_eq!(
            route(&mut world, &binds, &held(escape, ESCAPE, true)),
            Held::Ui
        );
        assert!(world.ui.dialog().is_none(), "Return To Game closed it");
        assert_eq!(
            route(&mut world, &binds, &held(escape, ESCAPE, false)),
            Held::Ui
        );
        assert_eq!(world.ui.take_requests(), []);

        world.open_logout();
        let enter = egui::Key::Enter;
        assert_eq!(
            route(&mut world, &binds, &held(enter, ENTER, true)),
            Held::Ui
        );
        assert_eq!(world.ui.take_requests(), [WorldRequest::LogOut]);
        assert_eq!(
            route(&mut world, &binds, &held(enter, ENTER, false)),
            Held::Ui
        );
    }

    /// With no dialog up the UI leaves the keys: Escape is the view's, the
    /// bound `0x87` opens the dialog, the rest walk.
    #[test]
    fn keys_the_ui_leaves_go_to_the_view_and_the_walk() {
        let mut binds = KeyBinds::unbound();
        binds.set(KeySlot::new(F12).expect("a slot"), action::LOGOUT_DIALOG.0);
        let mut world = World::new();
        let escape = held(egui::Key::Escape, ESCAPE, true);
        assert_eq!(route(&mut world, &binds, &escape), Held::Escape);
        let f12 = held(egui::Key::F12, F12, true);
        assert_eq!(route(&mut world, &binds, &f12), Held::LogoutDialog);
        let w = held(egui::Key::W, W, true);
        assert_eq!(route(&mut world, &binds, &w), Held::Walk);
        let enter = held(egui::Key::Enter, ENTER, true);
        assert_eq!(route(&mut world, &binds, &enter), Held::Walk);
        let no_layer = route_held(None::<&mut World>, &binds, &escape);
        assert_eq!(no_layer, Held::Escape, "no layer");
        let text = GameKeyboard::Text("SENTINEL".to_owned());
        assert_eq!(route(&mut world, &binds, &text), Held::Nowhere);
    }

    /// Only a press is the view's Escape, and only a
    /// first press opens the dialog — a release and an auto-repeat go on to
    /// the walk.
    #[test]
    fn releases_and_repeats_are_the_walks() {
        let mut binds = KeyBinds::unbound();
        binds.set(KeySlot::new(F12).expect("a slot"), action::LOGOUT_DIALOG.0);
        let mut world = World::new();
        let escape_up = held(egui::Key::Escape, ESCAPE, false);
        assert_eq!(route(&mut world, &binds, &escape_up), Held::Walk);
        let f12_repeat = GameKeyboard::Key {
            key: Some(egui::Key::F12),
            ui_key: F12,
            pressed: true,
            repeat: true,
            modifiers: egui::Modifiers::NONE,
        };
        assert_eq!(route(&mut world, &binds, &f12_repeat), Held::Walk);
    }

    /// Ctrl+Shift+H while the walk holds the keyboard (`crate::hide_ui`):
    /// the toggle ahead of the game layer, its repeat nobody's, a bare H the
    /// walk's; under the logout dialog (modal) the chord is not the root's;
    /// a rebound chord follows the binds.
    ///
    /// Fails when `route_held` lacks the chord check: Ctrl+Shift+H walks.
    #[test]
    fn the_interface_chord_toggles_ahead_of_the_layer_but_not_under_a_modal() {
        const H: u8 = 0x48;
        const U: u8 = 0x55;
        let chord = |key: egui::Key, ui_key: u8, repeat: bool| GameKeyboard::Key {
            key: Some(key),
            ui_key,
            pressed: true,
            repeat,
            modifiers: crate::hide_ui::tests::CTRL_SHIFT,
        };
        let mut binds = KeyBinds::unbound();
        let mut world = World::new();
        let h = chord(egui::Key::H, H, false);
        assert_eq!(route(&mut world, &binds, &h), Held::HideUi);
        let h_repeat = chord(egui::Key::H, H, true);
        assert_eq!(route(&mut world, &binds, &h_repeat), Held::Nowhere);
        let bare = held(egui::Key::H, H, true);
        assert_eq!(route(&mut world, &binds, &bare), Held::Walk);
        assert_eq!(route_held(None::<&mut World>, &binds, &h), Held::HideUi);
        world.open_logout();
        assert_eq!(route(&mut world, &binds, &h), Held::Nowhere, "modal");
        let mut world = World::new();
        binds.set_hide_ui(eden_client::keybinds::HotKey::new(U, 6).expect("a chord"));
        assert_eq!(route(&mut world, &binds, &h), Held::Walk, "rebound away");
        let u = chord(egui::Key::U, U, false);
        assert_eq!(route(&mut world, &binds, &u), Held::HideUi);
    }

    /// The logout dialog opens on whatever key the binds give `0x87` (F12
    /// in the client's defaults), never on a fixed key.
    #[test]
    fn the_logout_dialog_follows_the_binds() {
        let mut binds = KeyBinds::unbound();
        assert!(!super::opens_logout(&binds, F12), "unbound");
        binds.set(KeySlot::new(F12).expect("a slot"), action::LOGOUT_DIALOG.0);
        assert!(super::opens_logout(&binds, F12));
        binds.set(KeySlot::new(F12).expect("a slot"), u16::from(F12));
        binds.set(
            KeySlot::new(CAPS_LOCK).expect("a slot"),
            action::LOGOUT_DIALOG.0,
        );
        assert!(!super::opens_logout(&binds, F12), "rebound away");
        assert!(super::opens_logout(&binds, CAPS_LOCK));
        assert!(!super::opens_logout(&binds, u8::MAX), "not a slot");
    }

    /// The 4th mouse button, a key with no name, fires what it is bound to,
    /// and is the walk's where it is bound to nothing here.
    ///
    /// Fails when `route_held` handles named keys only.
    #[test]
    fn a_mouse_button_fires_its_action() {
        const FOURTH: u8 = 0x6e;
        let press = GameKeyboard::Key {
            key: None,
            ui_key: FOURTH,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let mut binds = KeyBinds::unbound();
        let mut world = World::new();
        assert_eq!(route(&mut world, &binds, &press), Held::Walk);
        let slot = KeySlot::new(FOURTH).expect("a slot");
        binds.set(slot, action::LOGOUT_DIALOG.0);
        assert_eq!(route(&mut world, &binds, &press), Held::LogoutDialog);
    }

    /// A pad action with no key takes the view's routes by itself: `0x8c`
    /// toggles the world map (with no key bound to it anywhere), the
    /// mission map and logout likewise; a walk action and Cancel Action go
    /// to the walk, both ways; a map's release is nobody's. Fails if the routes
    /// read through a bound key (nothing would open).
    #[test]
    fn a_keyless_pad_action_takes_the_view_routes() {
        use eden_client::keybinds::KeyAction;
        use eden_client::keybinds::gamepad::PadAction::{Down, Up};
        let binds = KeyBinds::unbound();
        assert_eq!(binds.keys_for(KeyAction(0x8c)).count(), 0);
        assert_eq!(super::pad_route(Down(KeyAction(0x8c))), Held::WorldMap);
        assert_eq!(super::pad_route(Up(KeyAction(0x8c))), Held::Nowhere);
        assert_eq!(super::pad_route(Down(KeyAction(0xb6))), Held::MissionMap);
        assert_eq!(
            super::pad_route(Down(action::LOGOUT_DIALOG)),
            Held::LogoutDialog
        );
        assert_eq!(super::pad_route(Down(action::MOVE_FORWARD)), Held::Walk);
        assert_eq!(super::pad_route(Up(action::MOVE_FORWARD)), Held::Walk);
        assert_eq!(super::pad_route(Down(action::CANCEL_ACTION)), Held::Walk);
    }
}
