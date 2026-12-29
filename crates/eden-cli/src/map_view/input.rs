//! Mouse, keys, touch and controller, for the world and its interface.

use super::session::{env_world_map_at, env_world_map_due};
use super::{MapView, egui_covers, held_map_pointer, world_cursor};

impl MapView {
    /// The compass presses' targets and walks, run
    /// as the session's own select and walk (`controlled` the agent the
    /// player controls).
    fn compass_clicks(&mut self, controlled: Option<u32>) {
        for click in self.maps_hud.take_compass_clicks() {
            match click {
                crate::maps_hud::CompassClick::Target(agent) => {
                    crate::agent_view::selection::select(
                        self.content.as_ref(),
                        agent,
                        controlled == Some(agent),
                    );
                    self.world_ui(|ui, _, _| ui.follow_target_key(agent));
                }
                crate::maps_hud::CompassClick::MoveTo(at) => {
                    crate::agent_view::input::walk_to(self.content.as_ref(), at);
                }
            }
        }
    }

    /// The game layer's input half: a lost focus first lets go of the Alt /
    /// Control holds (their key-ups will not come); then the layer takes what
    /// it uses of `input`; then a name tag's click selects as a world click
    /// would.
    #[allow(clippy::too_many_lines, reason = "one arm per input")]
    pub(super) fn world_input(
        &mut self,
        input: &mut egui::RawInput,
        split: &mut crate::frame_timing::FrameSplit,
    ) {
        if input
            .events
            .iter()
            .any(|event| matches!(event, egui::Event::WindowFocused(false)))
        {
            self.world_ui(|ui, _, _| ui.release_name_keys());
        }
        // Files dropped on the window (egui-winit's
        // `dropped_files`) are texture packs to install.
        let dropped: Vec<std::path::PathBuf> = std::mem::take(&mut input.dropped_files)
            .into_iter()
            .map(|file| file.path().to_path_buf())
            .collect();
        if !dropped.is_empty() {
            self.world_ui(|ui, tree, _| ui.files_dropped(tree, &dropped));
        }
        // GWToolbox's activity (`world_ui::hud::qol_social`).
        self.world_ui(|ui, _, _| ui.qol_input_events(&input.events, std::time::Instant::now()));
        let typing = self.ctx.egui_wants_keyboard_input();
        self.world_ui(|ui, tree, _| ui.qol_middle_button(tree, &mut input.events, typing));
        let looking = crate::agent_view::input::mouse_looking(self.content.as_ref());
        split.mark("gw prelude");
        if let Some(overlay) = self.overlay.as_mut() {
            overlay.set_look(looking);
            overlay.input(input, &self.ctx, &mut |name| split.mark(name));
        }
        let (selections, controlled) = self
            .world_ui(|ui, _, _| (ui.take_selections(), ui.controlled_agent()))
            .unwrap_or_default();
        for agent in selections {
            crate::agent_view::selection::select(
                self.content.as_ref(),
                agent,
                controlled == Some(agent),
            );
        }
        for agent in self
            .world_ui(|ui, _, _| ui.take_deselections())
            .unwrap_or_default()
        {
            crate::agent_view::hud::deselect(self.content.as_ref(), agent);
        }
        // The player's model state, for the EquipItem hotkey.
        let model_state = crate::agent_view::api::player_model_state(self.content.as_ref());
        self.world_ui(|ui, _, _| ui.set_own_model_state(model_state));
        self.compass_clicks(controlled);
        // The `Move` hotkeys' walks (`GW::Agents::Move`).
        for at in self
            .world_ui(|ui, _, _| ui.take_move_hotkeys())
            .unwrap_or_default()
        {
            crate::agent_view::input::walk_to(self.content.as_ref(), at);
        }
        // `/explore`, its confirm box and the pull-backs.
        self.explore_frame();
        // `/cam lock|unlock|fog`.
        if let Some(orders) = self.world_ui(|ui, _, _| ui.take_cam_orders()) {
            if let Some(on) = orders.free_camera {
                crate::agent_view::input::set_free_camera(self.content.as_ref(), Some(on));
            }
            if let Some(shown) = orders.fog {
                self.clock.set_fog_shown(shown);
            }
        }
        // A Start menu row or icon for a map the view owns.
        for action in self
            .world_ui(|ui, _, _| ui.take_view_actions())
            .unwrap_or_default()
        {
            if action == crate::maps_hud::world::OPEN_WORLD_MAP {
                self.toggle_world_map();
            } else if action == crate::maps_hud::mission::OPEN_MISSION_MAP {
                self.toggle_mission_map();
            }
        }
        // `EDEN_OPEN_WORLD_MAP=<frames>` opens the world map
        // once, that many frames in (window timing runs; no clicks).
        // The offline viewer has no world UI: one is opened for the switch.
        if env_world_map_at().is_some() && self.overlay.is_none() {
            let device = [self.size.width, self.size.height];
            match crate::ui_demo::overlay::GameOverlay::open_with(
                None,
                device,
                crate::world_ui::WorldUi::build,
            ) {
                Ok(overlay) => self.set_overlay(overlay),
                Err(error) => {
                    crate::report(&format_args!("EDEN_OPEN_WORLD_MAP: no world UI: {error}"));
                }
            }
        }
        if env_world_map_due() {
            // Offline there is no session mission (the map opens on its
            // zone) nor an exploration grid: the bench's (`ingame_shot`),
            // mission `EDEN_UI_INGAME_MISSION` (default 10).
            if self.maps_hud.travel_here().is_none() {
                let mission = std::env::var("EDEN_UI_INGAME_MISSION")
                    .ok()
                    .and_then(|t| t.trim().parse().ok())
                    .unwrap_or(10);
                self.set_map_mission(Some(mission), None);
                self.maps_hud.bench_fog();
            }
            // `EDEN_OPEN_WORLD_MAP_SIZE=<w>x<h>`, the window's
            // outer size for the run (borderless: 3440x1392).
            if let Some(window) = self.surface.as_ref()
                && let Some([w, h]) = std::env::var("EDEN_OPEN_WORLD_MAP_SIZE")
                    .ok()
                    .and_then(|s| {
                        let (w, h) = s.trim().split_once('x')?;
                        Some([w.parse().ok()?, h.parse().ok()?])
                    })
            {
                window.resize(w, h);
            }
            self.toggle_world_map();
        }
        // `/scwiki` / `/hom` pages, through the wiki opener;
        // skill-list: the wiki's own pages as the quests'.
        let (urls, wikis, links) = self
            .world_ui(|ui, _, _| (ui.take_web_urls(), ui.take_wiki_urls(), ui.take_link_urls()))
            .unwrap_or_default();
        if !urls.is_empty() {
            self.maps_hud.open_web(urls);
        }
        self.maps_hud.open_wikis(wikis);
        // Chat's web links: any http(s) address (`Wiki::open_link`).
        self.maps_hud.open_links(links);
        split.mark("world input");
    }

    /// The Clicker hotkey's clicks (`HotkeyToggle` Clicker), each a
    /// left press and release at the pointer, added to this frame's input
    /// (Eden's own input path; never an OS input).
    /// Mobile: a finger coming down on the open world (no UI frame under it)
    /// in the left 40% of a session's window is the movement stick
    /// (`EDEN_TOUCH_STICK=0` turns it off).
    pub(crate) fn touch_stick_at(&self, pos: [f32; 2], size: eden_platform::SurfaceSize) -> bool {
        #[allow(clippy::cast_precision_loss, reason = "window pixels")]
        let left = pos[0] < size.width as f32 * 0.4;
        self.session_world.is_some()
            && left
            && std::env::var_os("EDEN_TOUCH_STICK").is_none_or(|v| v != "0")
            && !self
                .overlay
                .as_ref()
                .is_some_and(|o| o.is_mobile() || o.swiping() || o.ui_at(pos))
    }

    /// Mobile: a finger on the open world outside the stick's side is held
    /// as a possible camera drag (`EDEN_TOUCH_CAMERA=0` turns it off).
    pub(crate) fn touch_camera_at(&self, pos: [f32; 2], size: eden_platform::SurfaceSize) -> bool {
        #[allow(clippy::cast_precision_loss, reason = "window pixels")]
        let right = pos[0] >= size.width as f32 * 0.4;
        self.session_world.is_some()
            && right
            && std::env::var_os("EDEN_TOUCH_CAMERA").is_none_or(|v| v != "0")
            && !self
                .overlay
                .as_ref()
                .is_some_and(|o| o.is_mobile() || o.swiping() || o.ui_at(pos))
    }

    /// The mobile interface's stick and swipe zone take their fingers first
    /// (`WorldUi::mobile_fingers`); nothing while it is off.
    pub(super) fn touch_input(&mut self, input: &mut egui::RawInput) {
        if !self
            .overlay
            .as_ref()
            .is_some_and(super::super::ui_demo::overlay::GameOverlay::is_mobile)
        {
            return;
        }
        let now_ms = input.time.unwrap_or_default() * 1000.0;
        let placing = self.maps_hud.flag_dropping();
        let touch = self
            .world_ui(|ui, tree, _| ui.mobile_fingers(tree, &mut input.events, now_ms, placing));
        if let Some(touch) = touch {
            crate::agent_view::input::apply_touch(self.content.as_ref(), touch);
        }
    }

    /// Mobile: a two-finger pinch is the wheel at the fingers' midpoint, so
    /// the frame under it zooms (the world map, the mission map, the camera).
    pub(super) fn pinch_input(&mut self, input: &mut egui::RawInput) {
        // A second finger while one scrolls a list does nothing.
        if self
            .overlay
            .as_ref()
            .is_some_and(super::super::ui_demo::overlay::GameOverlay::swiping)
        {
            self.pinch.feed(&input.events);
            return;
        }
        let pinch = self.pinch.feed_dropping_presses(&mut input.events);
        let Some(mid) = pinch.mid.filter(|_| pinch.steps != 0) else {
            return;
        };
        let modifiers = self.ctx.input(|i| i.modifiers);
        input
            .events
            .push(egui::Event::PointerMoved(egui::pos2(mid[0], mid[1])));
        #[allow(clippy::cast_precision_loss, reason = "a few notches")]
        input.events.push(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, pinch.steps as f32),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers,
        });
    }

    pub(super) fn clicker_input(&mut self, input: &mut egui::RawInput) {
        let clicks = self
            .world_ui(|ui, _, _| ui.take_clicker_clicks())
            .unwrap_or(0);
        if clicks == 0 {
            return;
        }
        let Some(pos) = self.ctx.input(|i| i.pointer.latest_pos()) else {
            return;
        };
        for _ in 0..clicks {
            for pressed in [true, false] {
                input.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: self.ctx.input(|i| i.modifiers),
                });
            }
        }
    }

    /// A frame's input, before the map's controls see what is left: the
    /// window's chrome, the view's bound actions, then the game layer.
    pub(super) fn take_input(
        &mut self,
        input: &mut egui::RawInput,
        split: &mut crate::frame_timing::FrameSplit,
    ) -> (
        Option<eden_platform::WindowCommand>,
        crate::window_chrome::EguiChrome,
    ) {
        // The borderless window's own buttons and frame take their presses
        // first (`window_chrome`); the strip is the UI's under an egui panel
        // or a game frame.
        let (ctx, panel, overlay) = (&self.ctx, self.list.panel, self.overlay.as_ref());
        let ui_at = |pos| {
            egui_covers(ctx, panel, pos)
                || overlay.is_some_and(|overlay| overlay.takes_strip(pos, ctx))
        };
        // With a game layer the buttons are the client's art, drawn by it.
        let taken = match overlay.map(crate::ui_demo::overlay::GameOverlay::scale) {
            Some(scale) => self.chrome.intercept_game(input, ctx, &scale, ui_at),
            None => self.chrome.intercept_egui(input, ctx, self.size, ui_at),
        };
        let buttons = self.chrome.buttons();
        if let Some(overlay) = self.overlay.as_mut() {
            overlay.set_chrome(buttons);
        }
        // The interface toggle among the keys egui got, ahead of the game layer
        // and the view's actions (`crate::hide_ui`).
        let modal = self
            .overlay
            .as_ref()
            .is_some_and(crate::ui_demo::overlay::GameOverlay::modal);
        if crate::hide_ui::take(input, self.binds.hide_ui(), modal) {
            self.toggle_interface();
        }
        // A bound view action among the keys egui got (the dialog's F12).
        self.view_actions_from(input);
        split.mark("chrome input");
        // The game layer first: what it takes (a press on its frames, a key its
        // tree used) never reaches the map's controls. Its draw waits for the
        // name tags, below.
        self.world_input(input, split);
        taken
    }

    /// The world's cursor ([`world_cursor`]) into `out`: the game layer's
    /// `gw` cursor unless egui covers the pointer, hidden while `looking`.
    pub(super) fn set_world_cursor(
        &mut self,
        gw: Option<&eden_ui::game::GameFrame>,
        looking: bool,
        out: &mut egui::PlatformOutput,
    ) {
        // GWToolbox's "Guild Wars cursor size" (`MouseFix`).
        if let Some(side) = self.world_ui(|ui, _, _| ui.cursor_side())
            && let Some(overlay) = self.overlay.as_mut()
        {
            overlay.set_cursor_side(side);
        }
        // The borderless frame's resize edge first: its press is the frame's
        // before the UI's (`window_chrome`).
        if let Some(edge) = self.chrome.cursor().filter(|_| !looking) {
            if let Some(overlay) = self.overlay.as_mut() {
                overlay.apply_cursor(edge, out);
            } else {
                out.cursor_icon = eden_ui::game::cursor::fallback_icon(edge);
                out.cursor_image = None;
            }
            return;
        }
        let over_egui = self
            .ctx
            .input(|input| input.pointer.latest_pos())
            .is_some_and(|pos| egui_covers(&self.ctx, self.list.panel, pos));
        if let Some((gw, overlay)) = gw.zip(self.overlay.as_mut())
            && let Some(kind) = world_cursor(gw.cursor, over_egui, looking)
        {
            overlay.apply_cursor(kind, out);
        }
    }

    /// The hover pick's pointer ([`Self::hover_pointer`]) for the agents.
    pub(super) fn set_hover_pointer(&self, ctx: &egui::Context, map: Option<&egui::Response>) {
        let pointer = self.hover_pointer(ctx, map);
        // The mobile interface's stick takes every button on its area.
        let on_stick = self
            .overlay
            .as_ref()
            .is_some_and(super::super::ui_demo::overlay::GameOverlay::is_mobile)
            && ctx.input(|i| {
                let left = i.content_rect().width() * crate::world_ui::STICK_WIDTH;
                i.pointer.latest_pos().is_some_and(|p| p.x < left)
            });
        let free = map
            .and_then(|response| held_map_pointer(ctx, response))
            .is_some_and(|pos| !self.takes_right_press(pos, ctx.pixels_per_point()));
        self.camera_hover.set(!on_stick && free);
        crate::agent_view::input::set_pointer(self.content.as_ref(), pointer);
    }

    /// Whether a game frame takes a right press at `pos`, points. An ordinary
    /// window does not: the camera turns from there.
    fn takes_right_press(&self, pos: egui::Pos2, ppp: f32) -> bool {
        self.overlay
            .as_ref()
            .is_some_and(|overlay| overlay.wants_right_press([pos.x * ppp, pos.y * ppp]))
    }

    /// Where the pointer is for the hover pick and the walk's click-hold
    /// steering, from the map's response: over the map and not over a game
    /// frame, at its window pixel.
    pub(super) fn hover_pointer(
        &self,
        ctx: &egui::Context,
        map: Option<&egui::Response>,
    ) -> crate::world_ui::HoverPointer {
        let ppp = ctx.pixels_per_point();
        let pixel = map
            .and_then(|response| held_map_pointer(ctx, response))
            .filter(|pos| {
                !self
                    .overlay
                    .as_ref()
                    .is_some_and(|overlay| overlay.wants_pointer([pos.x * ppp, pos.y * ppp]))
            })
            .and_then(|pos| {
                crate::map_controls::pointer_pixel(pos, ppp, [self.size.width, self.size.height])
            });
        pixel.map_or(crate::world_ui::HoverPointer::Elsewhere, |pixel| {
            crate::world_ui::HoverPointer::Over {
                pixel,
                buttons: ctx.input(|input| input.pointer.any_down()),
            }
        })
    }
}
