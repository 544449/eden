//! `EDEN_UI_DEMO=1`: the game-layer demo dialog in a window.
//!
//! ```text
//! EDEN_UI_DEMO=1 EDEN_GAME_DAT=<archive> [EDEN_GAME_EXE=<game exe>] eden-cli
//! ```
//!
//! A 1280x800 window, a flat dark clear, and `eden_ui::game::demo`'s scene driven
//! by the real mouse and keyboard. Keys go to the tree first (the order: a
//! focused game control, then egui while it wants the keyboard); a press
//! neither used is one of the demo's:
//!
//! | Key | Does |
//! |---|---|
//! | `PageUp` / `PageDown` | cycle the six `UiScaleLevel`s (printed; the window title is fixed at open) |
//! | `F5` | reset every window to its default placement, reopening closed ones |
//! | `F6` | toggle the probe overlay: egui, `ProbeRow`s only, plus outlines of the focused window's frames and popups |
//! | `F7` | toggle the resize mode, Client (the client's one grip) or Edges; printed, shown in F6, saved in the layout |
//! | `F8` | cycle the client-string language through the populated ones; printed and shown in F6 |
//! | `Ctrl+Shift+H` | hide the game layer, as the client's interface toggle does |
//! | `Esc` | quit, once the tree has not used it (the newest popup, a cancel button) |
//!
//! The keys above `Ctrl+Shift+H` are the demo's alone: the game's screens
//! share this window and do nothing with them ([`Content::demo_keys`]).
//!
//! While a game control holds the keyboard, `eden-platform` withholds keys, text
//! and IME from egui and hands them to
//! `SurfaceHandler::game_keyboard`; the OS IME window is placed on that
//! control through `platform_output.ime`. The tree's clock advances
//! every frame; an idle demo sleeps until input or the tree's next timer
//! (`Tree::next_tick`). Copy, cut and paste in a game edit go straight between
//! the tree and the OS clipboard (`eden_platform::Clipboard`).
//!
//! The layout is saved when the tree reports a drop or a resize end, and at
//! exit; it is loaded at start and applied with no screen clamp.
//!
//! # Two layers, one pass
//!
//! The game draw list is recorded first and egui's overlay second, through one
//! `UiPass` ([`UiFrame::game_then_egui`]). Pointer input goes to whichever layer
//! took the press until its release; with no capture, egui is asked
//! first. `pixels_per_point` enters only to turn egui's point-space input into
//! device pixels; the game draw arm never sees it.
//!
//! The game layer's 3D viewports (the "Character" window's doll)
//! draw inside that pass: the draw list is split at each slot
//! ([`UiFrame::segments`]), the doll scene renders into its rect after a
//! depth clear limited to it, and later UI draws over it. The tree's camera
//! input (drag, wheel) reaches the doll through `ui_viewport_scene::Doll`.
//!
//! No game text reaches egui: the overlay prints `ProbeRow` fields, and a row's
//! `text` is a [`TextSource`](eden_ui::game::TextSource) tag, never a string.
//!
//! # Host and content
//!
//! The window, the keys, the IME, the clipboard, the strings and the probe are
//! the host's ([`GameScene`], [`run_game_window`]); what the tree holds is a
//! [`Content`]. The demo dialog is [`DemoContent`]; `ui_pregame` supplies the
//! login and character-select screens over the pregame backdrop through the
//! same host, so both modes route input by one code path.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eden_client::ui_art::UiArtError;
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::Language;
use eden_platform::{Clipboard, GameKeyboard};
use eden_render::RenderError;
use eden_render::ui_viewport::UiViewports;
use eden_ui::game::demo::{
    DemoEvent, DemoIds, build_demo_tips, build_demo_with_forms, on_notify, reset_all,
    script_shot_states, sync_resize_check,
};
use eden_ui::game::inspect::{ProbeRow, grip_rects, probe, snapshot};
use eden_ui::game::widgets::tooltip::TipLayer;
use eden_ui::game::{
    GameFrame, GameInput, KeyEvent, LayoutFile, Notify, ResizeMode, Resources, Tree, UiScale,
    UiScaleLevel,
};

use crate::epaint_adapter::{UiFrame, UiTextures};
use crate::map_view::surface_retry::BuildRetry;
pub(crate) use crate::ui_content::{CLEAR, Content, DEMO_SIZE, PhoneBack, ViewportFrameInput};
use crate::window_chrome::{Placement, WindowChrome, game_takes};

#[cfg(test)]
pub(crate) mod container_pages;
#[cfg(test)]
mod hud_hits;
mod input;
#[cfg(test)]
pub(crate) mod late_art;
#[cfg(test)]
mod overflow;
pub(crate) mod overlay;
mod phone_keyboard;
pub(crate) mod pinch;
mod probe;
#[cfg(test)]
pub(crate) mod real_data;
mod scene;
#[cfg(test)]
mod tip_labels;
pub(crate) use crate::game_exe::game_exe;
use crate::report::ui_demo_report as report;
pub(crate) use crate::run_env::{GAME_DAT_ENV, GAME_EXE_ENV};
use crate::ui_pregame::PregameContent;
use crate::ui_viewport_scene::{Doll, decode_character};
#[cfg(test)]
use input::wheel_notches;
use input::{
    KeyIn, caps_lock_from_text, egui_keys, game_button, game_mods, game_ui_key, is_back,
    press_lost, route, wheel_input,
};
pub(crate) use probe::probe_line;
use probe::{Outline, outlines, paint_outlines, topmost_window};
pub(crate) use scene::{GameScene, SceneCache};

/// Opens the window when set to `1`.
pub(crate) const DEMO_ENV: &str = "EDEN_UI_DEMO";
/// The layout file's name in Eden's local data directory
/// (`crate::launcher::profile`).
const LAYOUT_FILE: &str = "eden-ui-layout.txt";

/// Why the scene could not be built.
#[derive(Debug)]
pub(crate) enum DemoError {
    /// `EDEN_GAME_DAT` is not set.
    NoArchive,
    /// The archive is set, but the game data will not open from it.
    Source {
        /// The archive, as shown (redacted).
        dat: String,
        /// Why.
        error: String,
    },
    /// No game program beside the archive, and `EDEN_GAME_EXE` is not set.
    NoExe,
    /// The archive would not open. Every variant ends the run.
    Art {
        /// Why.
        error: UiArtError,
    },
}

impl std::fmt::Display for DemoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoArchive => write!(
                f,
                "{GAME_DAT_ENV} is not set; the game layer needs the archive"
            ),
            Self::Source { dat, error } => write!(
                f,
                "the game data will not open from {dat} ({error}); point {GAME_DAT_ENV} at \
                 the game's Gw.dat"
            ),
            Self::NoExe => write!(
                f,
                "no Gw.exe beside the archive; set {GAME_EXE_ENV} to the game program"
            ),
            Self::Art { error } => write!(f, "the UI art will not open: {error}"),
        }
    }
}

/// The game window's renderer would not start: its whole cause and what a
/// player can do (the renderer's own text names only the step that failed).
pub(crate) fn graphics_failure(error: &eden_render::RenderError) -> String {
    format!(
        "the graphics will not start ({}); Eden draws with Vulkan: install or update the \
         graphics card's driver",
        crate::map_frame::error_chain(error)
    )
}

impl DemoError {
    /// The game data did not open over `dat`: [`Self::NoArchive`] when none
    /// is set, else [`Self::Source`] naming it (a set path is never "not set").
    pub(crate) fn source(dat: Option<&Path>, error: &dyn std::error::Error) -> Self {
        match dat {
            None => Self::NoArchive,
            Some(dat) => Self::Source {
                dat: crate::launcher::crash::redact(
                    &dat.display().to_string(),
                    crate::launcher::profile::process_env,
                ),
                // The store's own text names only the source; the cause is below it.
                error: crate::map_frame::error_chain(error),
            },
        }
    }
}

/// Builds a content into a fresh tree. The forms file is handed over, owned,
/// for contents that rebuild later (a screen switch).
pub(crate) type Build = fn(&mut Tree, &mut Resources, Option<UiForms>) -> Box<dyn Content>;

/// The game demo dialog (`eden_ui::game::demo`) and its doll.
pub(crate) struct DemoContent {
    ids: DemoIds,
    /// The demo's tooltips, painted over the tree.
    tips: TipLayer,
    /// The paper doll in the demo's 3D viewport, `None` if it would not load
    /// (the UI then shows through the slot).
    doll: Option<Doll>,
    /// The client's Options window, on F11 (`crate::options`).
    options: crate::options::OptionsHost,
}

impl DemoContent {
    /// [`Build`] for the demo.
    #[allow(
        clippy::needless_pass_by_value,
        reason = "the `Build` signature: a content that rebuilds keeps the forms"
    )]
    pub(crate) fn build(
        tree: &mut Tree,
        res: &mut Resources,
        forms: Option<UiForms>,
    ) -> Box<dyn Content> {
        let ids = build_demo_with_forms(tree, res, forms.as_ref());
        let tips = build_demo_tips(&ids);
        Box::new(Self {
            ids,
            tips,
            doll: None,
            options: crate::options::OptionsHost::with_binds(crate::agent_view::input::key_binds()),
        })
    }
}

impl Content for DemoContent {
    fn demo_keys(&self) -> bool {
        true
    }

    fn on_notify(&mut self, tree: &mut Tree, _res: &mut Resources, notify: Notify) {
        let Some(notify) = self.options.on_notify(tree, notify) else {
            return;
        };
        // `DemoEvent::Close` needs nothing here: `on_notify` has already
        // hidden the dialog, and F5 shows it again.
        let _: DemoEvent = on_notify(tree, &self.ids, notify);
    }

    /// F11 (the default bind of the Options action): the Options window.
    fn key_first(
        &mut self,
        tree: &mut Tree,
        _res: &mut Resources,
        key: &KeyEvent,
        ui_key: Option<u8>,
    ) -> bool {
        self.options.search_key(tree, key)
            || (key.pressed && !key.repeat && self.options.capture_key(tree, ui_key))
            || self.options.default_key(tree, None, key, ui_key, false)
    }

    fn after_input(&mut self, tree: &mut Tree, res: &mut Resources) {
        self.options.frame(tree, res);
    }

    fn ui_scale_request(&mut self) -> Option<UiScaleLevel> {
        self.options.scale_request()
    }

    fn language_request(&mut self) -> Option<Language> {
        self.options.language_request()
    }

    fn language_chosen(&mut self, language: Language) {
        self.options.set_language(language);
    }

    /// Every demo window shown again at its default placement.
    fn reset(&mut self, tree: &mut Tree, _res: &mut Resources) {
        reset_all(tree);
    }

    fn sync(&mut self, tree: &mut Tree) {
        // The Options box shows the resize mode; it must not go stale.
        sync_resize_check(tree, &self.ids);
    }

    fn tips(&mut self) -> Option<&mut TipLayer> {
        Some(&mut self.tips)
    }

    fn load_viewports(&mut self, viewports: Option<&mut UiViewports>) {
        self.doll = load_doll(viewports);
    }

    fn feed_viewports(
        &mut self,
        viewports: &mut UiViewports,
        frame: &ViewportFrameInput<'_>,
    ) -> Result<(), RenderError> {
        match self.doll.as_mut() {
            Some(doll) => doll.update(viewports, frame.events),
            None => Ok(()),
        }
    }

    fn shot_pages(&self) -> &'static [&'static str] {
        &["ui_demo"]
    }

    /// Button 1 hovered, button 2 drawn pressed, button 3 as built (disabled):
    /// the states the pointer alone cannot hold at once, set by the scene's
    /// own hook, which reads positions from the tree.
    fn shot_page(&mut self, tree: &mut Tree, _res: &mut Resources, _page: usize) {
        script_shot_states(tree, &self.ids);
    }
}

/// Loads the layout file, if there is one. A malformed file is reported and
/// ignored: the dialog then opens at its default.
fn load_layout(path: &Path) -> Option<LayoutFile> {
    let text = std::fs::read_to_string(path).ok()?;
    match LayoutFile::decode(&text) {
        Ok(file) => Some(file),
        Err(error) => {
            report(&format_args!("{}: {error}; using defaults", path.display()));
            None
        }
    }
}

fn save_layout(path: &Path, file: &LayoutFile) {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
        && let Err(error) = std::fs::create_dir_all(parent)
    {
        report(&format_args!("{}: {error}", parent.display()));
        return;
    }
    if let Err(error) = std::fs::write(path, file.encode()) {
        report(&format_args!("{}: {error}", path.display()));
    }
}

/// Loads the doll into a renderer's viewports: the pregame default character
/// from `EDEN_GAME_DAT`, or the placeholder. A failure is reported, not fatal:
/// the viewport slot then draws nothing and the UI behind it shows.
pub(crate) fn load_doll(viewports: Option<&mut UiViewports>) -> Option<Doll> {
    let Some(viewports) = viewports else {
        report(&format_args!("the renderer has no viewport pass; no doll"));
        return None;
    };
    match Doll::load(viewports, decode_character().as_ref()) {
        Ok(doll) => Some(doll),
        Err(error) => {
            report(&format_args!("the doll will not load: {error}"));
            None
        }
    }
}

/// The resize mode as the demo prints it.
const fn resize_mode_name(mode: ResizeMode) -> &'static str {
    match mode {
        ResizeMode::Client => "Client",
        ResizeMode::Edges => "Edges",
    }
}

/// The pref value as `s{n}`, the name the shot files use.
pub(crate) fn level_tag(level: UiScaleLevel) -> String {
    format!("s{}", level.value())
}

/// Opens the demo window and runs it until it closes.
pub(crate) fn run_ui_demo() -> ExitCode {
    run_game_window(&demo_spec())
}

/// The demo window: its title, the demo dialog, and its layout file in
/// Eden's local data directory.
fn demo_spec() -> WindowSpec {
    WindowSpec {
        title: "Eden -- game UI demo",
        build: DemoContent::build,
        layout: crate::launcher::profile::data_file(LAYOUT_FILE),
    }
}

/// What a game window opens: its title, its content and its layout file.
#[derive(Clone)]
pub(crate) struct WindowSpec {
    /// The window title (fixed at open).
    pub(crate) title: &'static str,
    /// The content built into the tree.
    pub(crate) build: Build,
    /// The layout file, loaded at start and saved on a drop, a resize end and
    /// at exit; `None` without a local data directory (nothing is kept).
    pub(crate) layout: Option<PathBuf>,
}

/// Whether `EDEN_GAME_DAT` is set, reported when not. Checked before a window
/// exists: a window that opens and draws nothing is the demo's worst answer.
pub(crate) fn archive_present() -> bool {
    let present = crate::launcher::profile::game_dat().is_some();
    if !present {
        report(&format_args!("{}", DemoError::NoArchive));
    }
    present
}

/// The window a game window over `spec` opens.
pub(crate) fn window_config(spec: &WindowSpec) -> eden_platform::WindowConfig {
    eden_platform::WindowConfig {
        title: spec.title.to_string(),
        width: DEMO_SIZE[0],
        height: DEMO_SIZE[1],
        borderless: crate::window_chrome::borderless_requested(),
        cover_monitor: crate::window_chrome::window_mode_requested().covers_monitor(),
        // The focus-on-launch switch.
        focus_on_launch: crate::qol_window::focus_on_launch(),
        restore: crate::window_chrome::saved_os_window(),
    }
}

/// Opens a game window over `spec`'s content and runs it until it closes.
pub(crate) fn run_game_window(spec: &WindowSpec) -> ExitCode {
    if !archive_present() {
        return ExitCode::FAILURE;
    }
    let ctx = egui::Context::default();
    let handler = UiDemo::new(spec, ctx.clone());
    match eden_platform::run(&window_config(spec), &ctx, handler) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            report(&format_args!("{error}"));
            ExitCode::FAILURE
        }
    }
}

/// Which layer holds the pointer from a press to its release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layer {
    Game,
    Egui,
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "independent states of the window's host"
)]
pub(crate) struct UiDemo {
    ctx: egui::Context,
    /// What the scene is built with once the surface exists.
    build: Build,
    scene: Option<GameScene>,
    renderer: Option<eden_render::WindowUi>,
    /// The window and its size, for a renderer built anew after a lost
    /// device ([`Self::rebuild_lost_device`]).
    surface: Option<Arc<eden_platform::WindowTarget>>,
    size: eden_platform::SurfaceSize,
    /// That build tried again after it failed.
    build_retry: BuildRetry,
    /// Uploads a skipped frame still owes (`epaint_adapter` `UiTextures::append`).
    pending: UiTextures,
    /// The content waits for a presented frame's picture.
    shot_asked: bool,
    layout: Option<PathBuf>,
    view: View,
    capture: Option<Layer>,
    /// The game tree last saw the pointer inside the window, so leaving to egui
    /// sends it one `PointerLeft`.
    game_has_pointer: bool,
    /// Mobile: the two-finger pinch, and the scale steps it asked for.
    pinch: pinch::Pinch,
    pinch_commands: Vec<Command>,
    /// The pointer, device pixels, for the probe.
    pointer: Option<[f32; 2]>,
    failed: Option<String>,
    exit: bool,
    /// The device size changed since the last frame, so hover is stale.
    resized: bool,
    /// Keyboard and IME the platform withheld from egui since the last frame
    /// (a game control held the keyboard), in arrival order.
    keyboard: Vec<KeyIn>,
    /// When the tree's clock last advanced.
    last_tick: Option<Instant>,
    /// The OS clipboard, for copy, cut and paste in a game edit.
    clipboard: Box<dyn Clipboard>,
    /// The modifiers the last key event carried (Shift, for the caps-lock
    /// inference).
    modifiers: egui::Modifiers,
    /// `EDEN_FRAME_TIMING`'s file, when it is set (`frame_timing`).
    timing: Option<crate::frame_timing::FrameTiming>,
    /// Caches an earlier scene kept, for the scene the surface builds
    /// ([`Self::with_cache`]).
    cache: Option<SceneCache>,
    /// The borderless window's caption buttons and frame (`window_chrome`).
    chrome: WindowChrome,
    /// The process's sound engine: the shell's, or opened at the first frame.
    audio: Option<crate::audio::SharedAudio>,
    /// The interface toggle's chord (`crate::hide_ui::chord`).
    hide_chord: eden_client::keybinds::HotKey,
}

impl UiDemo {
    /// The game window over `spec`'s content as a handler, before any surface:
    /// [`run_game_window`]'s loop or a shell hosting it on its own window drives
    /// it (`eden_platform::SurfaceHandler`). `ctx` is the loop's egui context.
    pub(crate) fn new(spec: &WindowSpec, ctx: egui::Context) -> Self {
        Self {
            ctx,
            build: spec.build,
            scene: None,
            renderer: None,
            surface: None,
            size: eden_platform::SurfaceSize {
                width: 0,
                height: 0,
            },
            build_retry: BuildRetry::default(),
            pending: UiTextures::default(),
            shot_asked: false,
            layout: spec.layout.clone(),
            view: View::default(),
            capture: None,
            game_has_pointer: false,
            pinch: pinch::Pinch::default(),
            pinch_commands: Vec::new(),
            pointer: None,
            failed: None,
            exit: false,
            resized: false,
            keyboard: Vec::new(),
            last_tick: None,
            clipboard: Box::new(eden_platform::SystemClipboard::new()),
            modifiers: egui::Modifiers::NONE,
            timing: crate::frame_timing::FrameTiming::from_env(),
            cache: None,
            chrome: WindowChrome::from_env(),
            audio: None,
            hide_chord: crate::hide_ui::chord(),
        }
    }

    /// Plays through `audio` (the shell's engine) instead of opening one.
    pub(crate) fn with_audio(mut self, audio: crate::audio::SharedAudio) -> Self {
        self.audio = Some(audio);
        self
    }

    /// The interface toggle (`crate::hide_ui`): the game layer's UI frames
    /// and caption buttons, and the F6 probe, hide; the scene stays. The
    /// shell carries it across a switch (one toggle for screens and world).
    pub(crate) fn set_interface_hidden(&mut self, hidden: bool) {
        self.view.hidden = hidden;
        self.chrome.set_ui_hidden(hidden);
        if let Some(scene) = self.scene.as_mut() {
            scene.set_interface_hidden(hidden);
        }
    }

    /// Whether the interface toggle hides the interface.
    pub(crate) const fn interface_hidden(&self) -> bool {
        self.view.hidden
    }

    /// The scene the surface builds starts from `cache` (an earlier scene's,
    /// [`Self::take_cache`]) rather than reading the art, the strings and the
    /// forms file again.
    pub(crate) fn with_cache(mut self, cache: Option<SceneCache>) -> Self {
        self.cache = cache;
        self
    }

    /// The window's last host's renderer, for `surface_ready` to keep
    /// (`WindowUi::with_viewports_from`) instead of building a device.
    pub(crate) fn with_renderer(mut self, renderer: Option<eden_render::WindowUi>) -> Self {
        self.renderer = renderer;
        self
    }

    /// The sound, when it is open (the app going to the background mutes it).
    pub(crate) fn audio(&self) -> Option<&crate::audio::SharedAudio> {
        self.audio.as_ref()
    }

    /// The renderer in use (a replaced native window, `crate::shell`).
    pub(crate) fn renderer_mut(&mut self) -> Option<&mut eden_render::WindowUi> {
        self.renderer.as_mut()
    }

    /// The native window was replaced (`crate::shell`): a renderer built from
    /// now on takes the new one, and a waiting build is tried at once.
    pub(crate) fn window_replaced(
        &mut self,
        window: Arc<eden_platform::WindowTarget>,
        size: eden_platform::SurfaceSize,
    ) {
        self.surface = Some(window);
        self.size = size;
        self.build_retry.wake(Instant::now());
    }

    /// The renderer, for the window's next host (`crate::shell`).
    pub(crate) const fn take_renderer(&mut self) -> Option<eden_render::WindowUi> {
        self.renderer.take()
    }

    /// The scene's caches, the scene gone (the shell hands them to the next
    /// screens). Call after `exiting`: the layout is saved from the scene.
    pub(crate) fn take_cache(&mut self) -> Option<SceneCache> {
        self.scene.take().map(GameScene::into_cache)
    }

    /// Hands the built content the shell's session
    /// (a content that is no pregame screen has no use for it). `false` before
    /// the surface (no content yet).
    pub(crate) fn attach_session(
        &mut self,
        link: crate::ui_flow::SessionLink,
        resume: Option<crate::ui_flow::SessionResume>,
    ) -> bool {
        let Some(scene) = self.scene.as_mut() else {
            return false;
        };
        let pregame = scene.content.as_any_mut();
        if let Some(pregame) = pregame.and_then(|c| c.downcast_mut::<PregameContent>()) {
            pregame.adopt_session(link, resume);
        }
        true
    }
}

/// The two display toggles.
#[derive(Debug, Default, Clone, Copy)]
struct View {
    /// `F6`: the egui probe overlay.
    probe: bool,
    /// `Ctrl+Shift+H` (`crate::hide_ui`): the game layer's UI frames and the
    /// probe are not drawn; the scene is. Uploads and ticks still apply.
    hidden: bool,
}

/// What a demo key asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Command {
    ScaleUp,
    ScaleDown,
    Reset,
    ToggleProbe,
    ToggleHide,
    /// F7: the resize mode, Client or Edges.
    ToggleResize,
    /// F8: the next client-string language.
    CycleLanguage,
    Quit,
}

/// What a demo key changed that the frame must follow up.
#[derive(Debug, Default, Clone, Copy)]
struct Done {
    /// Frames moved under a still pointer: re-hit it.
    rescaled: bool,
    /// The layout file is to be saved.
    save: bool,
}

/// Carries out one demo key on `scene` and the window's toggles.
fn apply_command(
    scene: &mut GameScene,
    view: &mut View,
    exit: &mut bool,
    command: Command,
) -> Done {
    let mut done = Done::default();
    match command {
        Command::ScaleUp | Command::ScaleDown => {
            done.rescaled = true;
            let level = if command == Command::ScaleUp {
                scene.level().next()
            } else {
                scene.level().prev()
            };
            scene.set_level(level);
            report(&format_args!(
                "level {level:?} (applied {:?}, chrome {})",
                scene.applied().inputs.level,
                scene.applied().chrome
            ));
        }
        Command::Reset => {
            scene.reset();
            done = Done {
                rescaled: true,
                save: true,
            };
        }
        Command::ToggleResize => {
            let mode = scene.toggle_resize_mode();
            report(&format_args!("resize mode: {}", resize_mode_name(mode)));
            // The layout file carries the mode (`resize client|edges`), and
            // the grips changed under a still pointer.
            done = Done {
                rescaled: true,
                save: true,
            };
        }
        Command::CycleLanguage => {
            if let Some(language) = scene.cycle_language() {
                scene.content.language_chosen(language);
                report(&format_args!("language {}", language.0));
                // Text widths change under a still pointer.
                done.rescaled = true;
            } else {
                report(&format_args!("no client strings: F8 does nothing"));
            }
        }
        Command::ToggleProbe => view.probe = !view.probe,
        Command::ToggleHide => {
            view.hidden = !view.hidden;
            scene.set_interface_hidden(view.hidden);
        }
        // The tree has already had the Esc (the newest popup, then the
        // window's cancel button), then the content; only one neither used
        // quits.
        Command::Quit => {
            if scene.content_escape() {
                done.rescaled = true;
            } else {
                *exit = true;
            }
        }
    }
    done
}

/// The demo key a press the UI did not use asks for. Ctrl+Shift+H is not one:
/// [`root_key`] takes it before the UI.
const fn command_for(key: egui::Key) -> Option<Command> {
    match key {
        egui::Key::PageUp => Some(Command::ScaleUp),
        egui::Key::PageDown => Some(Command::ScaleDown),
        egui::Key::F5 => Some(Command::Reset),
        egui::Key::F6 => Some(Command::ToggleProbe),
        egui::Key::F7 => Some(Command::ToggleResize),
        egui::Key::F8 => Some(Command::CycleLanguage),
        egui::Key::Escape => Some(Command::Quit),
        _ => None,
    }
}

/// [`command_for`] in a window whose content has `demo_keys`; any other
/// content only hands an unused Esc on ([`Content::escape`]).
fn command_in(demo_keys: bool, key: egui::Key) -> Option<Command> {
    command_for(key).filter(|&command| demo_keys || command == Command::Quit)
}

/// The root's own key ahead of the tree (`crate::hide_ui`): the interface
/// toggle's chord, past a focused control and not under a modal frame.
/// `Some` takes the key from the tree.
fn root_key(
    chord: eden_client::keybinds::HotKey,
    key: egui::Key,
    pressed: bool,
    repeat: bool,
    modifiers: egui::Modifiers,
    modal: bool,
) -> Option<eden_client::keybinds::HideUiKey> {
    let ui_key = eden_platform::keys::ui_key_from_egui(key);
    crate::hide_ui::key(chord, ui_key, modifiers, pressed, repeat, modal)
}

/// The routed pointer `event` into `scene`; whether it moved or resized a
/// window.
fn pointer_input(scene: &mut GameScene, event: GameInput) -> bool {
    if matches!(
        event,
        GameInput::PointerButton { pressed: true, .. } | GameInput::Button { pressed: true, .. }
    ) {
        scene.content_back_undone();
    }
    let notes = scene.input(event);
    (notes.iter()).any(|note| matches!(note, Notify::Moved(_) | Notify::Resized(_)))
}

impl UiDemo {
    fn note_failure(&mut self, error: &dyn std::fmt::Display) {
        let text = error.to_string();
        if self.failed.as_deref() != Some(text.as_str()) {
            report(&format_args!("{text}"));
            self.failed = Some(text);
        }
    }

    fn save(&self) {
        if let (Some(scene), Some(path)) = (self.scene.as_ref(), self.layout.as_deref()) {
            save_layout(path, scene.placements());
        }
    }

    /// Applies the keys and the routed pointer, ticks the tree by `dt`
    /// seconds, then draws the game layer.
    fn advance(
        &mut self,
        keys: Vec<KeyIn>,
        routed: Vec<GameInput>,
        focus_lost: bool,
        dt: f32,
    ) -> GameFrame {
        let mut save = false;
        let mut rescaled = false;
        let Some(scene) = self.scene.as_mut() else {
            return GameFrame::default();
        };
        // Text that landed since the last frame, before this frame's input.
        scene.land_strings();
        // The tree first (Esc closes a popup, a focused control takes its
        // keys, Tab moves the focus); a press it did not use is a demo key, in the demo.
        let mut commands = Vec::new();
        for input in keys {
            match input {
                KeyIn::Key {
                    key,
                    pressed,
                    repeat,
                    modifiers,
                } => {
                    self.modifiers = modifiers;
                    let modal = scene.tree().modal().is_some();
                    if let Some(root) =
                        root_key(self.hide_chord, key, pressed, repeat, modifiers, modal)
                    {
                        // Its repeat is nobody's.
                        if root == eden_client::keybinds::HideUiKey::Toggle {
                            commands.push(Command::ToggleHide);
                        }
                        continue;
                    }
                    let back = is_back(key, cfg!(target_os = "android"));
                    if back && pressed {
                        // One long press is one press.
                        let did = if repeat {
                            PhoneBack::Asked
                        } else {
                            scene.content_back()
                        };
                        self.exit |= did == PhoneBack::Exit;
                        if did != PhoneBack::Escape {
                            continue;
                        }
                    } else if pressed {
                        scene.content_back_undone();
                    }
                    let key = if back { egui::Key::Escape } else { key };
                    let used = game_ui_key(key).is_some_and(|gw| {
                        scene.key(
                            KeyEvent {
                                key: gw,
                                pressed,
                                mods: game_mods(modifiers),
                                repeat,
                            },
                            self.clipboard.as_mut(),
                        )
                    });
                    if !used && pressed && !repeat {
                        commands.extend(command_in(scene.demo_keys(), key));
                    }
                }
                KeyIn::Text(text) => {
                    scene.content_back_undone();
                    if let Some(on) = caps_lock_from_text(&text, self.modifiers.shift) {
                        scene.set_caps_lock(on);
                    }
                    scene.type_text(&text);
                }
                KeyIn::Commit(text) => scene.ime_commit(&text),
                KeyIn::Preedit(text) => scene.ime_preedit(&text),
            }
        }
        let pinched = !self.pinch_commands.is_empty();
        commands.append(&mut self.pinch_commands);
        for command in commands {
            let done = apply_command(scene, &mut self.view, &mut self.exit, command);
            rescaled |= done.rescaled;
            save |= done.save;
        }
        if pinched {
            let level = scene.level();
            scene.content.ui_scale_chosen(level);
        }
        // The caption buttons are UI too.
        self.chrome.set_ui_hidden(self.view.hidden);
        // The tree re-hit-tests hover only on a pointer event, and a re-scale
        // or a reset moved the frames under a still pointer.
        if (rescaled || self.resized)
            && self.game_has_pointer
            && let Some(at) = self.pointer
        {
            scene.input(GameInput::PointerMoved(at));
        }
        self.resized = false;
        // Hidden or not, the tree sees the pointer; its hit test skips a
        // hidden UI frame (the frame under a point).
        for event in routed {
            save |= pointer_input(scene, event);
        }
        if focus_lost {
            scene.cancel_pointer();
        }
        // A screen switch the input asked for, before the tick and the draw.
        scene.after_input();
        scene.tick(dt);
        scene.check_ime();
        let gw = scene.frame();
        if save {
            self.save();
        }
        gw
    }

    /// The borderless window's own buttons and frame take their presses
    /// before either layer sees them (`egui_wants`: egui has the pointer);
    /// the scene draws the buttons. A hidden frame takes no press.
    fn intercept_chrome(
        &mut self,
        input: &mut egui::RawInput,
        ppp: f32,
        egui_wants: bool,
    ) -> Option<eden_platform::WindowCommand> {
        let scene = self.scene.as_mut()?;
        let tree = scene.tree();
        let shown = !tree.interface_hidden();
        let window = self
            .chrome
            .intercept(input, ppp, Placement::of(tree.scale()), |p| {
                egui_wants || (shown && game_takes(tree, p))
            });
        scene.set_chrome(self.chrome.buttons());
        window
    }

    /// The frame's cursor: the borderless frame's resize edge first
    /// (`window_chrome`), else the game layer's `gw` unless egui's overlay has
    /// the pointer. A game capture (a resize drag) keeps the game cursor whatever
    /// egui says.
    fn frame_cursor(
        &self,
        ctx: &egui::Context,
        gw: eden_ui::game::CursorKind,
    ) -> Option<eden_ui::game::CursorKind> {
        let game_owns_pointer =
            self.capture == Some(Layer::Game) || !ctx.egui_wants_pointer_input();
        self.chrome.cursor().or(game_owns_pointer.then_some(gw))
    }

    /// The probe rows under the pointer, when the overlay is on.
    /// F6's outlines of the focused window's subtree; empty when F6 is off.
    fn focus_outlines(&self) -> Vec<Outline> {
        let Some(scene) = self.scene.as_ref().filter(|_| self.view.probe) else {
            return Vec::new();
        };
        let tree = scene.tree();
        let rows = snapshot(tree).rows;
        let focused = tree.focused_window().or_else(|| topmost_window(&rows));
        outlines(
            self.view.probe,
            &rows,
            focused,
            |id| tree.popup_of(id),
            |id| grip_rects(tree, id),
        )
    }

    fn probe_rows(&self) -> Vec<ProbeRow> {
        match (self.view.probe, self.scene.as_ref(), self.pointer) {
            (true, Some(scene), Some(at)) => {
                #[allow(
                    clippy::cast_possible_truncation,
                    reason = "a window coordinate fits i32; `as` saturates"
                )]
                let at = [at[0].floor() as i32, at[1].floor() as i32];
                probe(scene.tree(), at).0
            }
            _ => Vec::new(),
        }
    }

    /// Hands the tree's viewport events (drag, wheel) to the content's
    /// scenes (the doll's camera).
    fn feed_viewports(&mut self, gw: &GameFrame) {
        let Some(scene) = self.scene.as_mut() else {
            return;
        };
        let viewports = self
            .renderer
            .as_mut()
            .and_then(eden_render::WindowUi::viewports);
        if let Err(error) = scene.feed_viewports(viewports, gw) {
            self.note_failure(&error);
        }
    }

    /// Asks the renderer for this frame's picture when the content wants one;
    /// again after a skipped frame.
    fn ask_screenshot(&mut self) {
        if let Some(scene) = self.scene.as_mut()
            && scene.content.take_screenshot_request()
        {
            self.shot_asked = true;
        }
        if self.shot_asked
            && let Some(renderer) = self.renderer.as_mut()
        {
            renderer.request_screenshot();
        }
    }

    /// Hands the content the presented frame's picture; `true` when it had
    /// asked for one.
    fn give_screenshot(&mut self) -> bool {
        if !std::mem::take(&mut self.shot_asked) {
            return false;
        }
        let shot = self
            .renderer
            .as_mut()
            .and_then(eden_render::WindowUi::take_screenshot)
            .ok_or_else(|| "the presented frame could not be read back".to_owned());
        if let Some(scene) = self.scene.as_mut() {
            scene
                .content
                .screenshot(&mut scene.tree, &mut scene.res, shot);
        }
        true
    }

    /// Builds the renderer on `window` and loads the scene's viewports into
    /// it: the one the window's last host left (`crate::shell`), when there
    /// is one, its device and swapchain kept and the world dropped. Returns
    /// how long the renderer and the viewports took.
    fn build_renderer(
        &mut self,
        window: Arc<eden_platform::WindowTarget>,
    ) -> Result<[Duration; 2], RenderError> {
        let began = Instant::now();
        let kept = self.renderer.take();
        let size = [self.size.width, self.size.height];
        // Colour + depth: the game layer's 3D viewports draw inside the UI pass.
        let mut renderer = eden_render::WindowUi::with_viewports_from(kept, window, size)?;
        let built = began.elapsed();
        crate::start_clock::lap("graphics device");
        crate::bug_report::machine::note_card(renderer.card_probe());
        if let Some(scene) = self.scene.as_mut() {
            scene.load_viewports(renderer.viewports());
        }
        crate::start_clock::lap("backdrop");
        self.renderer = Some(renderer);
        self.build_retry.built(RENDERER);
        Ok([built, began.elapsed().saturating_sub(built)])
    }

    /// The renderer failed: a lost device starts the rebuild (`true`), any
    /// other failure is only noted. The start of a frame, its picture and a
    /// resize all end here, since the loss comes out at whichever waits for
    /// the frame in flight (`eden_render::frame_gate`).
    fn renderer_failed(&mut self, error: &RenderError) -> bool {
        let lost = error.is_device_lost();
        if lost {
            self.rebuild_lost_device(error);
        } else {
            self.note_failure(error);
        }
        lost
    }

    /// A lost device or surface never works again: the renderer is dropped
    /// and built anew on the same window, as the map view's
    /// (`MapView::rebuild_lost_device`). The scene stays, with what was
    /// typed into it.
    fn rebuild_lost_device(&mut self, error: &RenderError) {
        crate::exit_log::record(&format_args!(
            "the device was lost ({}): rebuilding the screens' renderer on the window",
            crate::map_frame::error_chain(error)
        ));
        self.drop_device();
        self.build_again();
    }

    /// The lost device's side of [`Self::rebuild_lost_device`], before the
    /// renderer is built anew.
    fn drop_device(&mut self) {
        // The old device's resources go first: a surface takes one swapchain.
        self.renderer = None;
        self.failed = None;
        // What is still owed was meant for the renderer just dropped; each
        // owner sends its textures whole again.
        self.pending = UiTextures::default();
        if let Some(scene) = self.scene.as_mut() {
            scene.new_renderer();
        }
        crate::shell::resend_font_atlas(&self.ctx);
    }

    /// Builds the renderer on the window again; a failure is tried again
    /// after a wait ([`Self::retry_build`]).
    fn build_again(&mut self) {
        let Some(window) = self.surface.clone() else {
            return;
        };
        if let Err(error) = self.build_renderer(window) {
            self.note_failure(&error);
            self.build_retry.build_failed(RENDERER, &error);
        }
    }

    /// A failed build whose wait is over is tried again.
    fn retry_build(&mut self) {
        if self.renderer.is_none() && self.build_retry.due(Instant::now()) {
            self.build_again();
        }
    }

    /// Draws and presents; returns whether it was skipped (the swapchain is
    /// out of date: tried again within `SKIPPED_RETRY`; or the device was
    /// lost and there is a new renderer, or none yet). A frame that
    /// did not present keeps its texture work for the next one. `began` is
    /// when this frame's host call started, and `host` its stages so far,
    /// for `EDEN_FRAME_TIMING`.
    fn present(
        &mut self,
        textures: UiTextures,
        frame: &UiFrame,
        (began, host): (Instant, &[eden_render::CpuPhase]),
    ) -> bool {
        let clear = self.scene.as_ref().map_or(CLEAR, GameScene::clear);
        let Some(renderer) = self.renderer.as_mut() else {
            // The next renderer gets every upload since the lost one.
            self.pending = textures.owed();
            return true;
        };
        let meshes = frame.meshes();
        let segments = frame.segments(&meshes);
        let drawn = renderer.render_segments(clear, &textures.uploads(), &segments, || {});
        self.pending = textures.settle(&drawn, |id| renderer.free_texture(id));
        match drawn {
            Ok(eden_render::Frame::Presented) => {
                if let Some(timing) = self.timing.as_mut()
                    && !timing.frame(
                        began,
                        (
                            renderer.last_phases(),
                            renderer.last_gpu_phases(),
                            (host, renderer.last_cpu_phases()),
                        ),
                        renderer.pipeline_stats(),
                    )
                {
                    self.timing = None;
                }
                false
            }
            Ok(eden_render::Frame::SkippedNeedsResize) => true,
            Err(error) => self.renderer_failed(&error),
        }
    }

    /// The egui overlay: the scale numbers and the probe rows at the pointer.
    fn overlay(ctx: &egui::Context, scale: &UiScale, resize: ResizeMode, rows: &[ProbeRow]) {
        egui::Window::new("UI probe (F6)")
            .default_pos([8.0, 8.0])
            .show(ctx, |ui| {
                ui.monospace(format!(
                    "level {:?}  language {} (F8)  chrome {:.4}  px/unit {:.4}  font_unit {:.4}  device {}x{}",
                    scale.inputs.level,
                    scale.inputs.language,
                    scale.chrome,
                    scale.px_per_unit,
                    scale.font_unit,
                    scale.device[0],
                    scale.device[1]
                ));
                ui.monospace(format!("resize mode: {} (F7)", resize_mode_name(resize)));
                ui.separator();
                if rows.is_empty() {
                    ui.monospace("(nothing under the pointer)");
                }
                for row in rows {
                    ui.monospace(probe_line(row));
                }
            });
    }
}

impl eden_platform::SurfaceHandler for UiDemo {
    fn surface_ready(
        &mut self,
        window: Arc<eden_platform::WindowTarget>,
        size: eden_platform::SurfaceSize,
    ) {
        self.surface = Some(Arc::clone(&window));
        self.size = size;
        let device = [size.width.max(1), size.height.max(1)];
        crate::start_clock::lap("window");
        let began = Instant::now();
        let cached = self.cache.is_some();
        let opened = match self.cache.take() {
            Some(cache) => Ok(GameScene::open_with(
                cache,
                device,
                UiScaleLevel::Normal,
                self.build,
            )),
            None => GameScene::open(device, UiScaleLevel::Normal, self.build),
        };
        match opened {
            Ok(mut scene) => {
                scene.budget_decodes();
                if let Some(file) = self.layout.as_deref().and_then(load_layout) {
                    scene.apply(&file);
                }
                // A toggle the shell carried over from the last host.
                scene.set_interface_hidden(self.view.hidden);
                report(&format_args!(
                    "level {:?}; layout file {}",
                    scene.level(),
                    self.layout
                        .as_deref()
                        .map_or_else(|| "(none)".into(), Path::to_string_lossy)
                ));
                self.scene = Some(scene);
            }
            Err(error) => {
                self.note_failure(&error);
                self.exit = true;
                return;
            }
        }
        let opened = began.elapsed();
        crate::start_clock::lap("screens");
        match self.build_renderer(window) {
            Ok([renderer, viewports]) => {
                // The switch's phases, with
                // `EDEN_FRAME_TIMING` only.
                if self.timing.is_some() {
                    tracing::info!(
                        cached,
                        scene_ms = millis(opened),
                        renderer_ms = millis(renderer),
                        viewports_ms = millis(viewports),
                        "ui: screens built"
                    );
                }
            }
            Err(error) => {
                self.note_failure(&graphics_failure(&error));
                self.exit = true;
            }
        }
    }

    fn surface_resized(&mut self, size: eden_platform::SurfaceSize) {
        self.size = size;
        self.build_retry.wake(Instant::now());
        if let Some(renderer) = self.renderer.as_mut()
            && let Err(error) = renderer.resize([size.width, size.height])
        {
            self.renderer_failed(&error);
        }
        if let Some(scene) = self.scene.as_mut() {
            scene.set_device([size.width, size.height]);
            self.resized = true;
        }
    }

    #[expect(clippy::too_many_lines, reason = "the demo's frame steps in order")]
    fn frame(&mut self, mut input: egui::RawInput) -> eden_platform::FrameOutput {
        let began = Instant::now();
        self.retry_build();
        // `frames_in_flight` 2: the frame still on the GPU finishes before
        // this one writes anything it reads (`WindowUi::begin_frame`).
        if let Some(renderer) = self.renderer.as_mut()
            && let Err(error) = renderer.begin_frame()
        {
            self.renderer_failed(&error);
        }
        // The stall watchdog's marks (`crate::frame_watch`), and
        // `EDEN_FRAME_TIMING`'s host columns.
        let mut split = crate::frame_timing::FrameSplit::start(began);
        split.mark("screens: frame in flight");
        let ctx = self.ctx.clone();
        let ppp = input.viewport().native_pixels_per_point.map_or_else(
            || ctx.pixels_per_point(),
            |native| native * ctx.zoom_factor(),
        );
        let egui_wants = ctx.egui_wants_pointer_input();
        let window = self.intercept_chrome(&mut input, ppp, egui_wants);
        // Texture packs dropped on the
        // pregame screens install as on the game window (the pregame's
        // Options list follows).
        let dropped: Vec<std::path::PathBuf> = std::mem::take(&mut input.dropped_files)
            .into_iter()
            .map(|file| file.path().to_path_buf())
            .collect();
        if !dropped.is_empty()
            && let Some(scene) = self.scene.as_mut()
        {
            let _ = scene.with_content_strings::<crate::ui_pregame::PregameContent, _>(
                |content, tree, res, _| {
                    let language = res.strings().language();
                    content.files_dropped(tree, &dropped, language);
                },
            );
        }

        // Withheld keys arrived before this frame's egui events were taken.
        let mut keys = std::mem::take(&mut self.keyboard);
        keys.extend(egui_keys(&input.events, ctx.egui_wants_keyboard_input()));
        // Mobile: a two-finger pinch steps the interface size.
        let mut pinch = self.pinch.feed(&input.events);
        if let Some(scene) = self.scene.as_mut() {
            scene.set_touch(ppp);
            // A second finger while one scrolls does nothing.
            if scene.tree().swiping() {
                pinch = pinch::PinchSteps::default();
            }
        }
        if pinch.began
            && let Some(scene) = self.scene.as_mut()
        {
            scene.cancel_pointer();
        }
        for _ in 0..pinch.steps.unsigned_abs() {
            self.pinch_commands.push(if pinch.steps > 0 {
                Command::ScaleUp
            } else {
                Command::ScaleDown
            });
        }
        let routed = route(
            &input.events,
            ppp,
            egui_wants,
            &mut self.capture,
            &mut self.game_has_pointer,
            &mut self.pointer,
        );
        let now = Instant::now();
        let dt = self
            .last_tick
            .replace(now)
            .map_or(0.0, |last| now.duration_since(last).as_secs_f32());
        let mut gw = self.advance(keys, routed, press_lost(&input.events), dt);
        split.mark("screens: advance");
        // The pregame backdrop and cards (a character switch stands the
        // new character here).
        self.feed_viewports(&gw);
        split.mark("screens: scene viewports");
        // The UI's sounds, the pregame scene's ambience and music, the audio
        // update (`crate::audio`).
        let previews = self
            .scene
            .as_mut()
            .map_or_default(|s| s.content.take_previews());
        {
            let mut audio = self
                .audio
                .get_or_insert_with(crate::audio::Audio::open_shared)
                .borrow_mut();
            for file in previews {
                let _ = audio.preview(file);
            }
            audio.screens_frame(gw.sounds.drain(..), input.focused);
        }

        let probe_rows = self.probe_rows();
        let focus_outlines = self.focus_outlines();
        let scale = self
            .scene
            .as_ref()
            .map(|scene| (scene.applied(), scene.tree().resize_mode()));
        // Ctrl+Shift+H hides the egui probe too (`crate::hide_ui`).
        let panels = !self.view.hidden;
        let probe_on = self.view.probe && panels;
        let mut output = ctx.run_ui(input, |ui| {
            if probe_on && let Some((scale, resize)) = scale.as_ref() {
                Self::overlay(ui.ctx(), scale, *resize, &probe_rows);
            }
            if panels {
                paint_outlines(ui.ctx(), &focus_outlines, ppp);
            }
        });
        // `Self::frame_cursor`. This demo never sets `capture_pointer`; a
        // frame that does must pass `CursorKind::Hidden`, or egui-winit
        // re-shows the cursor.
        if let Some(kind) = self.frame_cursor(&ctx, gw.cursor)
            && let Some(scene) = self.scene.as_mut()
        {
            scene.apply_cursor(kind, &mut output.platform_output);
        }
        // Egui-winit allows IME exactly while `ime` is set, so a game
        // edit holding the keyboard sets it, with the OS candidate window on
        // that control; a focused control that takes no text, or a credential
        // field, leaves IME off. Only the control's rect leaves the tree, never
        // a caret position.
        if let Some(scene) = self.scene.as_mut()
            && let Some(ime) = scene.ime_output(ppp)
        {
            output.platform_output.ime = Some(ime);
        }

        let mut textures = std::mem::take(&mut self.pending);
        textures.append(UiTextures::from_game_ui(&gw));
        textures.append(UiTextures::from_delta(std::mem::take(
            &mut output.textures_delta,
        )));
        let primitives =
            ctx.tessellate(std::mem::take(&mut output.shapes), output.pixels_per_point);
        let frame = UiFrame::game_then_egui(&gw, &primitives, output.pixels_per_point);
        split.mark("screens: input, UI and draw list");
        self.ask_screenshot();
        let skipped = self.present(textures, &frame, (began, split.marks()));
        let shown = !skipped && self.give_screenshot();

        let repaint_after = if let Some(wait) = self.build_retry.wait(Instant::now()) {
            // A failed renderer build waits for its next try.
            wait
        } else if skipped {
            eden_render::compose::SKIPPED_RETRY
        } else if shown {
            // What the content made of the picture.
            Duration::ZERO
        } else {
            let egui = output
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .map_or(Duration::MAX, |viewport| viewport.repaint_delay);
            // The tree's timers (scroll repeat, caret blink) wake the demo,
            // and so do strings still resolving (nothing else would draw
            // them); with neither it sleeps until input.
            self.scene
                .as_ref()
                .and_then(|scene| {
                    let strings = (!scene.strings_settled()).then_some(STRINGS_POLL);
                    // A moving camera draws every frame.
                    let moving = scene.animating().then_some(STRINGS_POLL);
                    [tick_delay(scene.next_tick()), strings, moving]
                        .into_iter()
                        .flatten()
                        .min()
                })
                .map_or(egui, |wake| egui.min(wake))
        };
        // The Options window's window-mode change, applied to the open window
        // at once (it is rare; it goes before this frame's other command).
        let window = self.chrome.live_window_mode().or(window);
        eden_platform::FrameOutput {
            platform_output: output.platform_output,
            repaint_after,
            exit: self.exit,
            capture_pointer: false,
            window,
        }
    }

    fn exiting(&mut self) {
        self.save();
    }

    fn window_state(&mut self, state: eden_platform::OsWindowState) {
        crate::window_chrome::save_os_window(state);
    }

    fn keyboard_captured(&self) -> bool {
        self.scene
            .as_ref()
            .is_some_and(GameScene::keyboard_captured)
    }

    fn game_keyboard(&mut self, event: GameKeyboard) {
        self.keyboard.extend(KeyIn::from_game(event));
    }
}

/// `d` in milliseconds, for a timing field.
pub(crate) fn millis(d: Duration) -> f64 {
    d.as_secs_f64() * MS_PER_SECOND
}

/// Milliseconds per second.
const MS_PER_SECOND: f64 = 1000.0;

/// The screens' renderer in the log's build lines (`BuildRetry`).
const RENDERER: &str = "the screens' renderer";

/// How soon the demo looks again while client strings are resolving: the
/// service has no wake of its own. Eden's number (one 60 Hz frame).
pub(crate) const STRINGS_POLL: Duration = Duration::from_millis(16);

/// When the tree next needs a tick, as a repaint delay; `None` when nothing
/// is timed. An unrepresentable hint (NaN, negative) means "now".
fn tick_delay(next_tick: Option<f32>) -> Option<Duration> {
    next_tick.map(|secs| Duration::try_from_secs_f32(secs).unwrap_or(Duration::ZERO))
}

#[cfg(test)]
mod tests;
