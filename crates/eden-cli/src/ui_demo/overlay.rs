//! A game frame tree over another handler's picture: the world's UI layer.
//!
//! The map viewer draws the world and its own egui; this layer is the game
//! tree on top of that world (the client draws its UI over the game frame).
//! Each frame it takes from the window's input what the game layer uses — a
//! press on a game frame and its release, the wheel over one, a key the tree
//! took — so the viewer's own controls never see them, and hands back the
//! tree's draw list for the viewer's render pass.
//!
//! Lean beside [`super::UiDemo`]: no demo keys, no probe, no IME (the
//! chat's message edit takes typed text only).

use std::time::Instant;

use eden_client::ui_strings::StringService;
use eden_platform::Clipboard;
use eden_ui::game::{
    CursorKind, GameFrame, GameInput, KeyEvent, MouseButton, Resources, Tree, UiKey, UiScaleLevel,
};

use super::{
    Build, DemoError, GameScene, SceneCache, game_button, game_mods, game_ui_key, wheel_input,
};

/// The game layer over a handler that is not a game window.
pub(crate) struct GameOverlay {
    scene: GameScene,
    pointer: PointerRoute,
    last_tick: Option<Instant>,
    clipboard: Box<dyn Clipboard>,
}

/// Which pointer events the game layer takes: a press on one of its frames
/// (`Tree::wants_pointer`) and everything until its release; the wheel over
/// one. A move is shared — both layers track the position — and the game
/// layer gets a leave when the pointer moves off its frames.
///
/// **Each button has its own capture**: a right release on the world is the
/// world's even while a left press on a game frame is held. With one flag for
/// all buttons the game layer would take it, egui would never see it, and the
/// follow camera's look (the right button's bit) would stay on.
///
/// **While the follow camera's look holds the pointer, the game layer takes
/// no press** ([`Self::look`]): the client's look freezes the cursor where the
/// right press hit the game view, so a press during it is the game view's.
/// Eden's hidden cursor moves under the confined grab and would land on a game
/// frame (a name tag, the chat).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct PointerRoute {
    /// A press went to the game layer; its release goes there too (any of
    /// [`Self::buttons`]).
    held: bool,
    /// The buttons whose press went to the game layer, `1 << index`.
    buttons: u8,
    /// The follow camera's look holds the pointer (last frame's).
    look: bool,
    /// The game layer was given the pointer's position (a leave is owed).
    has_pointer: bool,
    /// The last pointer position, device pixels (a wheel carries none).
    pointer: Option<[f32; 2]>,
}

impl PointerRoute {
    /// The game inputs `event` makes, and whether the game layer took it.
    /// `wants`: a game frame other than the root is under that device point.
    fn route(
        &mut self,
        event: &egui::Event,
        ppp: f32,
        wants: impl Fn([f32; 2], Option<MouseButton>) -> bool,
    ) -> (Vec<GameInput>, bool) {
        let device = |pos: egui::Pos2| [pos.x * ppp, pos.y * ppp];
        match *event {
            egui::Event::PointerMoved(pos) => {
                let p = device(pos);
                self.pointer = Some(p);
                if self.held || (!self.look && wants(p, None)) {
                    self.has_pointer = true;
                    (vec![GameInput::PointerMoved(p)], false)
                } else if std::mem::take(&mut self.has_pointer) {
                    (vec![GameInput::PointerLeft], false)
                } else {
                    (Vec::new(), false)
                }
            }
            egui::Event::PointerButton {
                pos,
                button,
                pressed,
                ..
            } => {
                let p = device(pos);
                let Some(button) = game_button(button) else {
                    return (Vec::new(), false);
                };
                let bit = 1u8 << button.index();
                let ours = if pressed {
                    !self.look && wants(p, Some(button))
                } else {
                    self.buttons & bit != 0
                };
                if !ours {
                    return (Vec::new(), false);
                }
                if pressed {
                    self.buttons |= bit;
                } else {
                    self.buttons &= !bit;
                }
                self.held = self.buttons != 0;
                let input = GameInput::Button {
                    pos: p,
                    button,
                    pressed,
                };
                (vec![input], true)
            }
            egui::Event::MouseWheel {
                unit,
                delta,
                source,
                ..
            } => match self.pointer.filter(|&p| !self.look && wants(p, None)) {
                Some(pos) => (vec![wheel_input(pos, unit, delta, source)], true),
                None => (Vec::new(), false),
            },
            egui::Event::PointerGone if !self.held && std::mem::take(&mut self.has_pointer) => {
                (vec![GameInput::PointerLeft], false)
            }
            // The release will not come.
            egui::Event::WindowFocused(false) => {
                self.held = false;
                self.buttons = 0;
                (Vec::new(), false)
            }
            _ => (Vec::new(), false),
        }
    }
}

impl GameOverlay {
    /// Whether a UI frame takes the pointer at `p` (device pixels).
    pub(crate) fn ui_at(&self, p: [f32; 2]) -> bool {
        self.scene.tree.wants_pointer(p)
    }

    /// Whether a finger scrolls a list: no other finger starts anything.
    pub(crate) fn swiping(&self) -> bool {
        self.scene.tree.swiping()
    }

    /// Whether the mobile interface is on.
    pub(crate) fn is_mobile(&self) -> bool {
        self.scene.tree.is_mobile()
    }

    /// Builds `build`'s content for a `device`-pixel window on `cache` when
    /// a scene kept one (the shell's screens before the world,
    /// `SceneCache`), else on the art, strings and forms it opens.
    ///
    /// # Errors
    ///
    /// [`DemoError`] without a cache: no archive, or the art will not open.
    pub(crate) fn open_with(
        cache: Option<SceneCache>,
        device: [u32; 2],
        build: Build,
    ) -> Result<Self, DemoError> {
        let device = [device[0].max(1), device[1].max(1)];
        let mut scene = match cache {
            Some(cache) => GameScene::open_with(cache, device, UiScaleLevel::Normal, build),
            None => GameScene::open(device, UiScaleLevel::Normal, build)?,
        };
        scene.budget_decodes();
        Ok(Self {
            scene,
            pointer: PointerRoute::default(),
            last_tick: None,
            clipboard: Box::new(eden_platform::SystemClipboard::new()),
        })
    }

    /// The renderer was lost and another takes this same layer: every
    /// texture is sent again (`Resources::new_renderer`).
    pub(crate) fn new_renderer(&mut self) {
        self.scene.res.new_renderer();
    }

    /// The layer's caches, for the next scene on a new renderer.
    pub(crate) fn into_cache(self) -> SceneCache {
        self.scene.into_cache()
    }

    /// The window's drawable area changed.
    pub(crate) fn set_device(&mut self, device: [u32; 2]) {
        if device[0] > 0 && device[1] > 0 {
            self.scene.set_device(device);
        }
    }

    /// One frame: [`Self::input`], then [`Self::draw`].
    #[cfg(test)]
    pub(crate) fn frame(&mut self, input: &mut egui::RawInput, ctx: &egui::Context) -> GameFrame {
        self.input(input, ctx, &mut |_| {});
        self.draw()
    }

    /// Whether the game layer takes a press at `pos` (egui points) on a
    /// borderless window's drag strip (`crate::window_chrome::game_takes`).
    pub(crate) fn takes_strip(&self, pos: egui::Pos2, ctx: &egui::Context) -> bool {
        let ppp = ctx.pixels_per_point();
        // A hidden frame takes no press.
        !self.interface_hidden()
            && crate::window_chrome::game_takes(self.scene.tree(), [pos.x * ppp, pos.y * ppp])
    }

    /// The borderless window's caption buttons, drawn by this layer with the
    /// client's art (`crate::window_chrome::WindowChrome::intercept_game`);
    /// `None` draws none.
    pub(crate) fn set_chrome(
        &mut self,
        chrome: Option<eden_ui::game::widgets::caption_buttons::CaptionButtons>,
    ) {
        self.scene.set_chrome(chrome);
    }

    /// The interface toggle (`crate::hide_ui`): the layer's UI frames go, its
    /// input then reaches the world (a hidden frame takes no press).
    pub(crate) fn set_interface_hidden(&mut self, hidden: bool) {
        self.scene.set_interface_hidden(hidden);
    }

    /// Whether the interface toggle hides the layer.
    pub(crate) fn interface_hidden(&self) -> bool {
        self.scene.interface_hidden()
    }

    /// The layer's scale (where its caption buttons sit).
    pub(crate) fn scale(&self) -> eden_ui::game::UiScale {
        *self.scene.tree().scale()
    }

    /// The tree's frame: its draw list. The world's name tags are placed
    /// between [`Self::input`] and this, once the agents have moved
    /// (`crate::world_ui::WorldUi::name_tags`).
    pub(crate) fn draw(&mut self) -> GameFrame {
        self.scene.frame()
    }

    /// Hands the content's viewport scenes this frame's camera input and
    /// the render targets `gw` samples (`GameScene::feed_viewports`): the
    /// world's Inventory doll.
    ///
    /// # Errors
    ///
    /// A GPU condition from an upload or a re-pose.
    pub(crate) fn feed_viewports(
        &mut self,
        viewports: Option<&mut eden_render::ui_viewport::UiViewports>,
        gw: &GameFrame,
    ) -> Result<(), eden_render::RenderError> {
        self.scene.feed_viewports(viewports, gw)
    }

    /// A frame's input half: the strings that landed, `input`'s events the
    /// game layer uses (taken out of `input`), the content's after-input and
    /// the tree's tick.
    /// `mark` names each step as it ends (the frame's
    /// `FrameSplit`).
    pub(crate) fn input(
        &mut self,
        input: &mut egui::RawInput,
        ctx: &egui::Context,
        mark: &mut dyn FnMut(&'static str),
    ) {
        let ppp = input.viewport().native_pixels_per_point.map_or_else(
            || ctx.pixels_per_point(),
            |native| native * ctx.zoom_factor(),
        );
        self.scene.set_touch(ppp);
        self.scene.land_strings();
        mark("gw strings");
        let events = std::mem::take(&mut input.events);
        input.events = events
            .into_iter()
            .filter(|event| !self.take(event, ppp, ctx))
            .collect();
        mark("gw events");
        self.scene.after_input();
        mark("gw after input");
        let now = Instant::now();
        let dt = self
            .last_tick
            .replace(now)
            .map_or(0.0, |last| now.duration_since(last).as_secs_f32());
        self.scene.tick(dt);
        mark("gw tick");
    }

    /// Writes `kind` (the layer's [`GameFrame::cursor`], or `Hidden` during a
    /// mouse look) into the frame's platform output: the client's art
    /// (`eden_ui::game::cursor`).
    pub(crate) fn apply_cursor(&mut self, kind: CursorKind, out: &mut egui::PlatformOutput) {
        self.scene.apply_cursor(kind, out);
    }

    /// The cursor size (the scene's `set_cursor_side`).
    pub(crate) fn set_cursor_side(&mut self, side: u16) {
        self.scene.set_cursor_side(side);
    }

    /// Whether the follow camera's look holds the pointer (`PointerRoute`'s
    /// look gate): set before [`Self::input`], from last frame's buttons.
    pub(crate) const fn set_look(&mut self, look: bool) {
        self.pointer.look = look;
    }

    /// Whether the game layer takes the pointer at this device position (a
    /// frame of its own is under it): the hover pick then stays.
    pub(crate) fn wants_pointer(&self, device_px: [f32; 2]) -> bool {
        self.scene.tree.wants_pointer(device_px)
    }

    /// Whether the game layer takes a right press at this device position
    /// (`Tree::wants_press`): a drag there is not the camera's then.
    pub(crate) fn wants_right_press(&self, device_px: [f32; 2]) -> bool {
        self.scene
            .tree
            .wants_press(device_px, MouseButton::Secondary)
    }

    /// Whether the layer needs frames without input: strings resolving, a
    /// timer in the tree, or the content moving on its own (a fade).
    pub(crate) fn wants_frames(&self) -> bool {
        !self.scene.strings_settled() || self.scene.next_tick().is_some() || self.scene.animating()
    }

    /// Whether a modal frame is up (the logout dialog): the layer then takes
    /// every pointer press and wheel (`Tree::wants_pointer`), and a key the
    /// tree did not use is not the game's either.
    pub(crate) fn modal(&self) -> bool {
        self.scene.tree.modal().is_some()
    }

    /// Whether a game control holds the keyboard (the chat's message edit):
    /// the viewer then keeps the platform's keys from egui, hands them and
    /// their text here ([`Self::game_key`], [`Self::game_text`]), and
    /// nothing walks.
    pub(crate) fn keyboard_captured(&self) -> bool {
        self.scene.keyboard_captured()
    }

    /// The content as `T`, with its tree and resources.
    pub(crate) fn with_content<T: 'static, R>(
        &mut self,
        f: impl FnOnce(&mut T, &mut Tree, &mut Resources) -> R,
    ) -> Option<R> {
        let GameScene {
            content, tree, res, ..
        } = &mut self.scene;
        let content = content.as_any_mut()?.downcast_mut::<T>()?;
        Some(f(content, tree, res))
    }

    /// [`Self::with_content`] with the client-string service too: what a
    /// content that submits server strings (the chat log) needs.
    pub(crate) fn with_content_strings<T: 'static, R>(
        &mut self,
        f: impl FnOnce(&mut T, &mut Tree, &mut Resources, &mut StringService) -> R,
    ) -> Option<R> {
        let GameScene {
            content,
            tree,
            res,
            strings,
            ..
        } = &mut self.scene;
        let content = content.as_any_mut()?.downcast_mut::<T>()?;
        Some(f(content, tree, res, strings))
    }

    /// A key the platform withheld from egui (the viewer's walk held the
    /// keyboard), in the tree's order: `true` when the game layer used it,
    /// and then it never reaches the walk (one target
    /// per key; the dialog's Esc and Enter win over the game's actions).
    pub(crate) fn game_key(&mut self, event: &eden_platform::GameKeyboard) -> bool {
        match *event {
            // A key egui has no name for still has its key code: Shift+2..5
            // (`@ # $ %` on a US layout) are the chat's raw keys
            // (`eden_ui::game::chat::keys::raw_key`).
            eden_platform::GameKeyboard::Key {
                key,
                ui_key,
                pressed,
                repeat,
                modifiers,
            } => self.key(key, ui_key, pressed, repeat, modifiers),
            _ => false,
        }
    }

    /// The OS text input's placement while a game edit that allows it holds
    /// the keyboard (the chat's): the on-screen keyboard on Android, the
    /// candidate window on the desktop. `None` otherwise (a credential field
    /// included), as the pregame screens' (`ui_demo`).
    pub(crate) fn ime_output(&mut self, ppp: f32) -> Option<egui::output::IMEOutput> {
        self.scene.ime_output(ppp)
    }

    /// Text the platform withheld from egui (a game control holds the
    /// keyboard): the focused control's, else no one's. Runtime text: it goes
    /// into the tree and nowhere else.
    pub(crate) fn game_text(&mut self, text: &str) {
        self.scene.type_text(text);
    }

    /// One key for the content's rules, then the tree; whether it was used.
    /// A key the tree has no name for is `UiKey::Other(key code)`: a bound
    /// action still reaches the content (`/`, `` ` ``), and a focused
    /// control still takes it.
    fn key(
        &mut self,
        key: Option<egui::Key>,
        ui_key: u8,
        pressed: bool,
        repeat: bool,
        modifiers: egui::Modifiers,
    ) -> bool {
        let gw = key
            .and_then(game_ui_key)
            .unwrap_or(UiKey::Other(u32::from(ui_key)));
        let event = KeyEvent {
            key: gw,
            pressed,
            mods: game_mods(modifiers),
            repeat,
        };
        self.scene
            .key_with(event, Some(ui_key), self.clipboard.as_mut())
    }

    /// `true` when the game layer uses `event` (it then never reaches the
    /// viewer).
    ///
    /// An egui window (the Dev window, last frame's place) is drawn over the
    /// game layer, so a press or the wheel there is egui's even over a game
    /// frame. A press on the world goes to the tree too, untaken: a left press
    /// there drops the key focus — so a click on the ground takes the keyboard
    /// back from the chat's edit — and any press there closes the popups.
    ///
    /// A focused egui widget (a text box) keeps the keyboard: its keys and
    /// text never reach the tree, whose bound keys (Backspace = `CharReply`)
    /// would focus the chat's edit; a press the tree takes is a press
    /// elsewhere, so egui's focus goes.
    fn take(&mut self, event: &egui::Event, ppp: f32, ctx: &egui::Context) -> bool {
        if matches!(event, egui::Event::Key { .. } | egui::Event::Text(_))
            && ctx.egui_wants_keyboard_input()
        {
            return false;
        }
        if let egui::Event::Key {
            key,
            physical_key,
            pressed,
            repeat,
            modifiers,
        } = *event
        {
            let ui_key = eden_platform::keys::ui_key_from_egui(physical_key.unwrap_or(key));
            return self.key(Some(key), ui_key, pressed, repeat, modifiers);
        }
        // Text egui got before the viewer held the keyboard for the focus.
        if let egui::Event::Text(text) = event {
            let focused = self.keyboard_captured();
            if focused {
                self.scene.type_text(text);
            }
            return focused;
        }
        let tree = &self.scene.tree;
        let egui_window = |p: [f32; 2]| {
            ctx.layer_id_at(egui::pos2(p[0] / ppp, p[1] / ppp))
                .is_some_and(|layer| layer.order != egui::Order::Background)
        };
        // The wheel's own search (`Tree::wants_wheel`): a name tag passes it
        // to the game view.
        let wheel = matches!(event, egui::Event::MouseWheel { .. });
        // A right or middle press passes the frames that do not take one
        // (most windows), so the camera orbits from there.
        let (inputs, taken) = self.pointer.route(event, ppp, |p, button| {
            !egui_window(p)
                && if wheel {
                    tree.wants_wheel(p)
                } else if let Some(button) = button {
                    tree.wants_press(p, button)
                } else {
                    tree.wants_pointer(p)
                }
        });
        if taken && matches!(event, egui::Event::PointerButton { pressed: true, .. }) {
            ctx.memory_mut(egui::Memory::stop_text_input);
        }
        // A press during the look is the game view's alone (see
        // `PointerRoute`): the tree, whose hit test would find the frame
        // under the hidden cursor, does not see it.
        //
        // The tree is told of the game view's presses AND their releases, so it
        // holds them while down (`Tree::world_held`): no
        // hover while one is down, and a right or middle one is a look that
        // keeps the pointer with the game view (`Tree::look_point`) from that
        // press on, not from the next frame's look.
        let world_press = match *event {
            egui::Event::PointerButton {
                pos,
                button,
                pressed: true,
                ..
            } if !taken && !self.pointer.look => {
                let p = [pos.x * ppp, pos.y * ppp];
                game_button(button)
                    .filter(|_| !egui_window(p))
                    .map(|button| GameInput::Button {
                        pos: p,
                        button,
                        pressed: true,
                    })
            }
            egui::Event::PointerButton {
                pos,
                button,
                pressed: false,
                ..
            } if !taken => game_button(button)
                .filter(|b| self.scene.tree.world_held() & (1 << b.index()) != 0)
                .map(|button| GameInput::Button {
                    pos: [pos.x * ppp, pos.y * ppp],
                    button,
                    pressed: false,
                }),
            _ => None,
        };
        for input in inputs.into_iter().chain(world_press) {
            let button = matches!(
                input,
                GameInput::Button { .. } | GameInput::PointerButton { .. }
            );
            self.scene.input(input);
            if button {
                self.scene.serve_pointer_clipboard(self.clipboard.as_mut());
            }
        }
        // The system took the finger back: its lift will not come.
        let lost = cfg!(target_os = "android")
            && self.pointer.held
            && matches!(event, egui::Event::PointerGone);
        if lost {
            self.pointer.held = false;
            self.pointer.buttons = 0;
        }
        if lost || matches!(event, egui::Event::WindowFocused(false)) {
            self.scene.cancel_pointer();
        }
        taken
    }
}

#[cfg(test)]
mod tests;
