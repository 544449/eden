//! `EDEN_BORDERLESS=1`: a borderless window, with the client's caption
//! buttons and a frame that moves and resizes it.
//!
//! ```text
//! EDEN_BORDERLESS=1 EDEN_UI_DEMO=1 EDEN_GAME_DAT=<archive> eden-cli
//! ```
//!
//! **An environment variable and not a command-line flag**, for `main.rs`'s
//! `MAP_ENV` reason: `eden_client::args` parses *retail's* command line,
//! and retail has no such option (its borderless state is the LOCAL pref
//! `0x25` `ScreenBorderless`: the Options window's Graphics → Resolution row,
//! which `crate::options::export_env` hands over as this variable's value
//! in `eden_render::switches` at start when the user has not set it). Every window
//! eden-cli opens reads it: the pregame, the map viewer and the game windows.
//!
//! Each frame, before anything else sees the input, [`WindowChrome::intercept`]
//! takes the pointer events it uses out of `egui::RawInput` and answers the
//! [`WindowCommand`] for `FrameOutput::window`:
//!
//! 1. a press on a caption button holds it; its release over the same button
//!    is the click, [`command_for`] the button (`eden_ui::game::widgets::caption_buttons`);
//! 2. else a press within `eden_platform::RESIZE_BORDER` of an edge resizes
//!    (never while maximised, `eden_platform::frame_hit`);
//! 3. else a press in the top `eden_platform::DRAG_STRIP` that no UI takes
//!    (the host's `ui_at`) moves the window, or, a second time within
//!    [`DOUBLE_CLICK`] seconds, toggles maximise;
//! 4. else the press is the UI's, as before.
//!
//! The pointer over a resize edge shows that edge's resize cursor
//! ([`WindowChrome::cursor`]), the client's grip art: a decorated window gets
//! it from the OS frame, which a borderless one lacks. Over the strip it stays
//! the UI's (the arrow), as the client keeps the arrow over a caption.
//!
//! The game windows draw the buttons with the client's art, through the game
//! draw list (`GameScene::set_chrome`), and so does the map viewer while it
//! carries a session's game layer ([`WindowChrome::intercept_game`]: placed by
//! that layer's scale). The pregame grid and the map viewer without a game
//! layer (the map explorer) draw **the same sheet through egui**
//! ([`ChromeArt`], [`EguiChrome::paint`]; the explorer's
//! `_[]X` are the client's), placed by the scale a game window of their size
//! has ([`egui_scale`]); drawn shapes stand in only when the sheet cannot be
//! read. Ctrl+Shift+H hides the buttons, as the client's are UI frames.
//!
//! Eden-original glue; the buttons' placement and art are the client's
//! (`eden_ui::game::widgets::caption_buttons`).

use eden_platform::{FrameHit, ResizeEdge, WindowCommand, frame_hit};
use eden_ui::game::inspect::probe;
use eden_ui::game::widgets::caption_buttons::{CaptionButton, CaptionButtons, SHEET, shown};
use eden_ui::game::{CursorKind, SystemCursor, Tree, UiScale, Unit};

/// Set to `1` to open every window borderless, `2` for windowed full screen
/// (borderless, covering the whole monitor); `0` decorated.
pub const BORDERLESS_ENV: &str = "EDEN_BORDERLESS";

/// The window mode, client value `0x25` (`ScreenBorderless`)'s rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowMode {
    /// Row 0: the OS frame.
    Windowed,
    /// Row 1: no OS frame.
    Borderless,
    /// Row 2: windowed full screen, no OS frame and covering the whole
    /// monitor (the client's mode 2 covers it).
    FullScreen,
}

impl WindowMode {
    /// The mode of value `0x25` (any other value reads as borderless).
    pub const fn from_pref(value: u32) -> Self {
        match value {
            0 => Self::Windowed,
            2 => Self::FullScreen,
            _ => Self::Borderless,
        }
    }

    /// Its [`BORDERLESS_ENV`] text.
    pub const fn switch_text(self) -> &'static str {
        match self {
            Self::Windowed => "0",
            Self::Borderless => "1",
            Self::FullScreen => "2",
        }
    }

    /// Whether the window has no OS frame.
    pub const fn borderless(self) -> bool {
        !matches!(self, Self::Windowed)
    }

    /// Whether the window covers its whole monitor.
    pub const fn covers_monitor(self) -> bool {
        matches!(self, Self::FullScreen)
    }

    /// The command that puts an open window in this mode.
    pub const fn command(self) -> WindowCommand {
        WindowCommand::SetWindowMode {
            borderless: self.borderless(),
            cover_monitor: self.covers_monitor(),
        }
    }
}

/// The mode [`BORDERLESS_ENV`] asks for (unset: windowed).
pub fn window_mode_requested() -> WindowMode {
    match eden_render::switches::var(BORDERLESS_ENV).as_deref() {
        Some("1") => WindowMode::Borderless,
        Some("2") => WindowMode::FullScreen,
        _ => WindowMode::Windowed,
    }
}

/// The OS window's last rect and state in the profile's prefs
/// (`eden_base::prefs`, `[prefs]` of `eden.toml`): `x,y,w,h,maximised`
/// ([`eden_platform::OsWindowState`]). **OURS**.
const OS_WINDOW_KEY: &str = "EdenOsWindow";

/// The prefs store for the OS window's rect: none in a test build or a
/// headless shot run (a shot keeps its fixed size and writes nothing).
fn os_window_store() -> Option<std::path::PathBuf> {
    let shot = [
        eden_base::run_env::MAP_SHOT_ENV,
        eden_base::run_env::PREGAME_SHOT_ENV,
        eden_base::run_env::WORLD_SHOT_ENV,
        eden_base::run_env::UI_SHOT_ENV,
        eden_base::run_env::INGAME_SHOT_ENV,
    ]
    .iter()
    .any(|name| std::env::var_os(name).is_some());
    if shot {
        None
    } else {
        eden_base::prefs::store()
    }
}

/// The last run's OS window ([`OS_WINDOW_KEY`]), for
/// `WindowConfig::restore`; `None` without one.
pub fn saved_os_window() -> Option<eden_platform::OsWindowState> {
    let text = os_window_store()
        .as_deref()
        .and_then(eden_base::prefs::read_text)?;
    os_window_from_prefs(&text)
}

/// [`OS_WINDOW_KEY`]'s line in the prefs text, decoded.
fn os_window_from_prefs(text: &str) -> Option<eden_platform::OsWindowState> {
    text.lines()
        .map(str::trim)
        .filter_map(|line| line.split_once(' '))
        .find(|(key, _)| *key == OS_WINDOW_KEY)
        .and_then(|(_, value)| eden_platform::OsWindowState::decode(value))
}

/// Keeps `state` for the next run (`SurfaceHandler::window_state`).
pub fn save_os_window(state: eden_platform::OsWindowState) {
    if let Some(path) = os_window_store() {
        eden_base::prefs::write_key(&path, OS_WINDOW_KEY, &state.encode());
    }
}

/// Whether [`BORDERLESS_ENV`] asks for a borderless window.
pub fn borderless_requested() -> bool {
    window_mode_requested().borderless()
}

/// Seconds between two presses on the strip that make a double-click.
/// egui's own `MAX_DOUBLE_CLICK_DELAY`.
pub const DOUBLE_CLICK: f64 = 0.3;

/// What a caption button's click asks of the window.
///
/// **`Restore` is maximise / restore, an Eden deviation**:
/// the client's restore button leaves borderless or fullscreen for a decorated
/// window. **`Close` goes through `SurfaceHandler::close_requested`**, the OS
/// close's path; the client's exit button quits at once.
pub const fn command_for(button: CaptionButton) -> WindowCommand {
    match button {
        CaptionButton::Minimise => WindowCommand::Minimise,
        CaptionButton::Restore => WindowCommand::ToggleMaximise,
        CaptionButton::Close => WindowCommand::Close,
    }
}

/// The resize cursor for a frame edge: the client's grip cursors
/// (`SystemCursor::for_grip`), so the window's edges look like a game window's
/// grip.
const fn edge_cursor(edge: ResizeEdge) -> SystemCursor {
    let (x, y) = match edge {
        ResizeEdge::North => (0, -1),
        ResizeEdge::South => (0, 1),
        ResizeEdge::West => (-1, 0),
        ResizeEdge::East => (1, 0),
        ResizeEdge::NorthWest => (-1, -1),
        ResizeEdge::NorthEast => (1, -1),
        ResizeEdge::SouthWest => (-1, 1),
        ResizeEdge::SouthEast => (1, 1),
    };
    match SystemCursor::for_grip(x, y) {
        Some(cursor) => cursor,
        None => SystemCursor::Arrow,
    }
}

/// Whether a game tree takes a press at `p` (device pixels), so the strip is
/// not empty there: it holds a capture, a modal frame is up, or the
/// innermost frame under `p` is narrower than the window and does not yield
/// the strip ([`eden_ui::game::Control::yields_drag_strip`]).
///
/// **A frame as wide as the window is a screen, not a control** (the login
/// screen's scene frame): Eden's reading, so that the pregame screens, which
/// cover the window, can still be dragged by their top. `Tree::wants_pointer`
/// answers `true` over them, which would make the strip dead on every game
/// screen. The login logo's click rect (OURS, the client's logo takes no click)
/// reaches into the strip from `y` 18 over its middle, so it yields the strip.
/// Every other control keeps its press there (character select's status and
/// territory lists, the world map's menus: `ui_demo::overflow`'s
/// `no_strip_press_on_a_control_drags_the_window`). On the mobile interface a
/// window that wide (a page of its menu) is no screen: its close box is up
/// there.
pub fn game_takes(tree: &Tree, p: [f32; 2]) -> bool {
    if tree.has_capture() || tree.modal().is_some() {
        return true;
    }
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a window coordinate fits i32; `as` saturates"
    )]
    let at = [p[0].floor() as i32, p[1].floor() as i32];
    #[allow(clippy::cast_precision_loss, reason = "a window width")]
    let window = tree.scale().device[0] as f32;
    probe(tree, at).0.last().is_some_and(|row| {
        let menu = tree.is_mobile() && tree.window_chrome(row.id).is_some();
        let screen = row.rect.w >= window - 1.0 && !menu;
        row.parent.is_some() && !screen && !tree.yields_drag_strip(row.id)
    })
}

/// Where the buttons are: device pixels per root unit, and the root's size
/// in units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    px_per_unit: f32,
    screen: [Unit; 2],
}

impl Placement {
    /// A game window's: its tree's scale.
    pub const fn of(scale: &UiScale) -> Self {
        Self {
            px_per_unit: scale.px_per_unit,
            screen: scale.screen,
        }
    }

    /// One unit per egui point on a `device`-pixel window (the tests').
    #[cfg(any(test, feature = "test-support"))]
    pub fn points(ppp: f32, device: [f32; 2]) -> Self {
        let ppp = if ppp > 0.0 { ppp } else { 1.0 };
        Self {
            px_per_unit: ppp,
            screen: [device[0] / ppp, device[1] / ppp],
        }
    }

    fn units(self, p: [f32; 2]) -> [Unit; 2] {
        [p[0] / self.px_per_unit, p[1] / self.px_per_unit]
    }

    fn device(self) -> [f32; 2] {
        [
            self.screen[0] * self.px_per_unit,
            self.screen[1] * self.px_per_unit,
        ]
    }
}

/// The borderless window's chrome state for one window.
#[derive(Clone, Copy, Debug, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent flags of one frame: borderless, a drag, a UI hold, the toggle"
)]
pub struct WindowChrome {
    borderless: bool,
    buttons: CaptionButtons,
    /// The OS took a press to move or resize: its release, if it arrives, is
    /// not the UI's.
    dragging: bool,
    /// The input time of the last press on the strip, for the double-click.
    last_strip: Option<f64>,
    /// The resize edge under the pointer, for [`Self::cursor`].
    edge: Option<ResizeEdge>,
    /// The UI holds a primary press: its cursor stays until the release,
    /// whatever edge the pointer crosses.
    ui_held: bool,
    /// Ctrl+Shift+H hides the interface (`crate::hide_ui`): the buttons are
    /// UI frames in the client, so they neither draw nor
    /// take a press; the edges and the strip still move and resize.
    ui_hidden: bool,
}

impl WindowChrome {
    /// The chrome of a window opened `borderless` or not.
    pub fn new(borderless: bool) -> Self {
        Self {
            borderless,
            ..Self::default()
        }
    }

    /// [`Self::new`] as [`BORDERLESS_ENV`] asks.
    pub fn from_env() -> Self {
        Self::new(borderless_requested())
    }

    /// The window became borderless (`true`) or decorated while open: the
    /// caption buttons and the frame's move and resize edges follow it; a
    /// held button lets go.
    pub fn set_borderless(&mut self, on: bool) {
        if on != self.borderless {
            self.buttons.cancel();
            self.edge = None;
        }
        self.borderless = on;
    }

    /// The Options window's live window-mode change
    /// (`crate::options::take_window_mode_request`), once: the chrome follows
    /// it and the command asks the window for it. `None` when nothing
    /// changed.
    pub fn live_window_mode(&mut self) -> Option<WindowCommand> {
        let mode = crate::options::take_window_mode_request()?;
        self.set_borderless(mode.borderless());
        Some(mode.command())
    }

    /// The interface toggle ([`Self::ui_hidden`]): hidden, a held button lets
    /// go and none takes a press.
    pub fn set_ui_hidden(&mut self, hidden: bool) {
        if hidden {
            self.buttons.cancel();
        }
        self.ui_hidden = hidden;
    }

    /// The buttons to draw, in their press state; `None` when they do not
    /// show (`eden_ui::game::widgets::caption_buttons::shown`: Eden is never mobile).
    pub fn buttons(&self) -> Option<CaptionButtons> {
        // On Android the window has no frame to move or resize: its edges are
        // the UI's, whatever the saved window mode.
        shown(self.borderless, cfg!(target_os = "android")).then_some(self.buttons)
    }

    /// The cursor the frame asks for: a resize edge's under the pointer
    /// ([`edge_cursor`]); `None` elsewhere, where the UI's cursor shows. Ahead
    /// of the UI's, as a press there is the frame's before the UI's.
    pub fn cursor(&self) -> Option<CursorKind> {
        self.buttons()?;
        self.edge.map(|edge| CursorKind::System(edge_cursor(edge)))
    }

    /// The resize edge at `p` (device pixels): not over a caption button,
    /// never while maximised (`frame_hit`).
    fn edge_at(p: [f32; 2], place: Placement, maximised: bool) -> Option<ResizeEdge> {
        if CaptionButton::at(place.units(p), place.screen).is_some() {
            return None;
        }
        match frame_hit(p, place.device(), maximised) {
            Some(FrameHit::Resize(edge)) => Some(edge),
            _ => None,
        }
    }

    /// Takes from `input` the pointer events the chrome uses and returns
    /// what to ask of the window. `ppp` turns egui points into device
    /// pixels; `ui_at(p)` (device pixels) says the UI takes a press there,
    /// so the strip is not empty. Nothing happens unless borderless.
    pub fn intercept(
        &mut self,
        input: &mut egui::RawInput,
        ppp: f32,
        place: Placement,
        ui_at: impl Fn([f32; 2]) -> bool,
    ) -> Option<WindowCommand> {
        self.buttons()?;
        let maximised = input.viewport().maximized.unwrap_or(false);
        let time = input.time;
        if maximised {
            self.edge = None;
        }
        let mut command = None;
        input.events.retain(|event| {
            let (keep, asked) = self.event(event, ppp, place, maximised, time, &ui_at);
            command = asked.or(command);
            keep
        });
        command
    }

    /// One event: whether it stays for the UI, and the command it makes.
    fn event(
        &mut self,
        event: &egui::Event,
        ppp: f32,
        place: Placement,
        maximised: bool,
        time: Option<f64>,
        ui_at: &impl Fn([f32; 2]) -> bool,
    ) -> (bool, Option<WindowCommand>) {
        let device = |pos: egui::Pos2| [pos.x * ppp, pos.y * ppp];
        match *event {
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                ..
            } => {
                // A drag's release may never come (the OS ate it).
                self.dragging = false;
                let p = device(pos);
                if !self.ui_hidden && self.buttons.press(place.units(p), place.screen) {
                    return (false, None);
                }
                match frame_hit(p, place.device(), maximised) {
                    Some(FrameHit::Resize(edge)) => {
                        self.dragging = true;
                        (false, Some(WindowCommand::DragResize(edge)))
                    }
                    Some(FrameHit::Move) if !ui_at(p) => {
                        self.dragging = true;
                        let double = time.zip(self.last_strip).is_some_and(|(now, then)| {
                            (0.0..=DOUBLE_CLICK).contains(&(now - then))
                        });
                        self.last_strip = if double { None } else { time };
                        let command = if double {
                            WindowCommand::ToggleMaximise
                        } else {
                            WindowCommand::DragMove
                        };
                        (false, Some(command))
                    }
                    _ => {
                        self.ui_held = true;
                        self.edge = None;
                        (true, None)
                    }
                }
            }
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                ..
            } => {
                self.ui_held = false;
                if self.buttons.captured() {
                    let click = self.buttons.release(place.units(device(pos)), place.screen);
                    (false, click.map(command_for))
                } else {
                    (!std::mem::take(&mut self.dragging), None)
                }
            }
            egui::Event::PointerMoved(pos) => {
                let p = device(pos);
                self.buttons.moved(place.units(p), place.screen);
                self.edge = (!self.ui_held)
                    .then(|| Self::edge_at(p, place, maximised))
                    .flatten();
                (true, None)
            }
            egui::Event::PointerGone => {
                self.edge = None;
                (true, None)
            }
            egui::Event::WindowFocused(false) => {
                self.buttons.cancel();
                self.dragging = false;
                self.ui_held = false;
                (true, None)
            }
            _ => (true, None),
        }
    }

    /// [`Self::intercept`] for a window drawn by egui alone (the pregame
    /// grid, the map viewer): its `device` pixels, placed as a game window of
    /// that size places them ([`egui_scale`]); `ui_at` in egui points.
    /// Returns the command and what [`EguiChrome::paint`] draws this frame.
    pub fn intercept_egui(
        &mut self,
        input: &mut egui::RawInput,
        ctx: &egui::Context,
        device: eden_platform::SurfaceSize,
        ui_at: impl Fn(egui::Pos2) -> bool,
    ) -> (Option<WindowCommand>, EguiChrome) {
        let ppp = input.viewport().native_pixels_per_point.map_or_else(
            || ctx.pixels_per_point(),
            |native| native * ctx.zoom_factor(),
        );
        let place = Placement::of(&egui_scale(device));
        let command = self.intercept(input, ppp, place, |p| {
            ui_at(egui::pos2(p[0] / ppp, p[1] / ppp))
        });
        let paint = EguiChrome {
            chrome: *self,
            ppp,
            place,
            game_draws: false,
        };
        (command, paint)
    }

    /// [`Self::intercept_egui`] for an egui window that carries a game layer
    /// (the map viewer in a session): the buttons are placed by that layer's
    /// `scale`, and the layer draws them with the client's art
    /// (`GameOverlay::set_chrome`), so the returned stand-in paints nothing.
    pub fn intercept_game(
        &mut self,
        input: &mut egui::RawInput,
        ctx: &egui::Context,
        scale: &UiScale,
        ui_at: impl Fn(egui::Pos2) -> bool,
    ) -> (Option<WindowCommand>, EguiChrome) {
        let ppp = input.viewport().native_pixels_per_point.map_or_else(
            || ctx.pixels_per_point(),
            |native| native * ctx.zoom_factor(),
        );
        let place = Placement::of(scale);
        let command = self.intercept(input, ppp, place, |p| {
            ui_at(egui::pos2(p[0] / ppp, p[1] / ppp))
        });
        let paint = EguiChrome {
            chrome: *self,
            ppp,
            place,
            game_draws: true,
        };
        (command, paint)
    }
}

/// The scale a game window of `device` pixels has at the Normal interface size
/// (the game layers' start, `GameOverlay::open_with`): language 0 at Normal makes
/// the chrome factor exactly 1 (the scale's `base == cur` arm), so no
/// font is read, and only the small-window fit and the ×0.9 follow the size.
/// The egui windows place their buttons by it, as the game windows do.
pub fn egui_scale(device: eden_platform::SurfaceSize) -> UiScale {
    let heights = eden_ui::game::FaceHeights {
        per_step: Vec::new(),
        base: 0,
    };
    UiScale::new(
        eden_ui::game::ScaleInputs::desktop(eden_ui::game::UiScaleLevel::Normal),
        &heights,
        [device.width.max(1), device.height.max(1)],
    )
}

/// The client's caption-button sheet (the archive 143762,
/// `eden_ui::game::widgets::caption_buttons::SHEET`) as an egui texture, for a window that draws
/// its buttons with egui: read once from the archive and executable the game
/// windows use (`EDEN_GAME_DAT`, `ui_demo::game_exe`), the first time the
/// buttons show. The read (an archive and executable open) runs on its own
/// thread, as the game layer's images wait for their decode budget; the
/// drawn-shape fallback stands in until it lands. Unreadable: reported once,
/// and the fallback stays.
#[derive(Default)]
pub struct ChromeArt {
    sheet: SheetState,
}

/// Where the caption sheet is ([`ChromeArt`]).
#[derive(Default)]
enum SheetState {
    #[default]
    Untried,
    /// Being read on its thread.
    Reading(std::sync::mpsc::Receiver<Result<egui::ColorImage, String>>),
    /// Read (`None`: unreadable).
    Done(Option<egui::TextureHandle>),
}

/// How soon the window looks again while the sheet is being read.
const SHEET_POLL: std::time::Duration = std::time::Duration::from_millis(16);

impl std::fmt::Debug for ChromeArt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChromeArt")
            .field("tried", &!matches!(self.sheet, SheetState::Untried))
            .field("loaded", &matches!(self.sheet, SheetState::Done(Some(_))))
            .finish()
    }
}

impl ChromeArt {
    /// The sheet's texture when `chrome` draws egui buttons this frame
    /// (its read started the first time, landed when done); `None`
    /// otherwise, while it is read, or unreadable.
    pub fn texture(&mut self, ctx: &egui::Context, chrome: &EguiChrome) -> Option<egui::TextureId> {
        if !chrome.draws_buttons() {
            return None;
        }
        if matches!(self.sheet, SheetState::Untried) {
            let (send, read) = std::sync::mpsc::channel();
            let spawned = std::thread::Builder::new()
                .name("caption-sheet".to_owned())
                .spawn(move || {
                    // Nobody listening: the window went away.
                    let _ = send.send(load_sheet());
                });
            self.sheet = match spawned {
                Ok(_) => SheetState::Reading(read),
                Err(error) => SheetState::Done(sheet_texture(ctx, Err(error.to_string()))),
            };
        }
        if let SheetState::Reading(read) = &self.sheet {
            match read.try_recv() {
                Ok(result) => self.sheet = SheetState::Done(sheet_texture(ctx, result)),
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(SHEET_POLL);
                    return None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.sheet =
                        SheetState::Done(sheet_texture(ctx, Err("the read stopped".to_owned())));
                }
            }
        }
        match &self.sheet {
            SheetState::Done(handle) => handle.as_ref().map(egui::TextureHandle::id),
            SheetState::Untried | SheetState::Reading(_) => None,
        }
    }
}

/// The read sheet as an egui texture; an unreadable one reported once.
fn sheet_texture(
    ctx: &egui::Context,
    read: Result<egui::ColorImage, String>,
) -> Option<egui::TextureHandle> {
    match read {
        Ok(image) => Some(ctx.load_texture(
            "eden.window_chrome.sheet",
            image,
            egui::TextureOptions::NEAREST,
        )),
        Err(error) => {
            eden_base::report(&format_args!(
                "caption buttons: the client's sheet {SHEET} will not read ({error}); \
                 drawn shapes stand in"
            ));
            None
        }
    }
}

/// The sheet's pixels from the user's archive, straight alpha into egui's.
fn load_sheet() -> Result<egui::ColorImage, String> {
    // The container first, the archive behind it.
    let dat = eden_base::profile::game_dat();
    let mut art = eden_client::ui_art::UiArt::open_game(None, dat.as_deref())
        .map_err(|error| error.to_string())?;
    let image = art.image(SHEET).map_err(|error| error.to_string())?;
    let size = [
        usize::try_from(image.width).map_err(|error| error.to_string())?,
        usize::try_from(image.height).map_err(|error| error.to_string())?,
    ];
    if size[0].checked_mul(size[1]).and_then(|n| n.checked_mul(4)) != Some(image.rgba.len()) {
        return Err(format!(
            "{}x{} with {} bytes",
            image.width,
            image.height,
            image.rgba.len()
        ));
    }
    Ok(egui::ColorImage::from_rgba_unmultiplied(size, &image.rgba))
}

/// One frame's egui chrome ([`WindowChrome::intercept_egui`]).
#[derive(Clone, Copy, Debug)]
pub struct EguiChrome {
    chrome: WindowChrome,
    ppp: f32,
    place: Placement,
    /// The game layer draws the buttons ([`WindowChrome::intercept_game`]).
    game_draws: bool,
}

impl EguiChrome {
    /// Whether [`Self::paint`] draws buttons: borderless, no game layer to draw
    /// them, and the interface not hidden.
    pub fn draws_buttons(&self) -> bool {
        !self.game_draws && !self.chrome.ui_hidden && self.chrome.buttons().is_some()
    }

    /// Each button's rect in egui points and its sheet cell's uv, as the game
    /// windows draw them (`CaptionButtons::draw`: the form rect at the
    /// placement's scale, `CaptionButton::uv`).
    fn button_rects(&self) -> Vec<(CaptionButton, egui::Rect, egui::Rect)> {
        let Some(buttons) = self.chrome.buttons() else {
            return Vec::new();
        };
        let k = self.place.px_per_unit / if self.ppp > 0.0 { self.ppp } else { 1.0 };
        CaptionButton::ALL
            .into_iter()
            .map(|button| {
                let r = button.rect(self.place.screen);
                let rect = egui::Rect::from_min_size(
                    egui::pos2(r.x * k, r.y * k),
                    egui::vec2(r.w * k, r.h * k),
                );
                let [u0, v0, u1, v1] = button.uv(buttons.pushed(button));
                (
                    button,
                    rect,
                    egui::Rect::from_min_max(egui::pos2(u0, v0), egui::pos2(u1, v1)),
                )
            })
            .collect()
    }

    /// The three buttons for a window with no game layer, in the client's
    /// places and at its size, over everything: the client's sheet
    /// (`sheet`, [`ChromeArt::texture`]) normal or pushed, else drawn shapes.
    /// Call inside the egui pass.
    pub fn paint(&self, ctx: &egui::Context, sheet: Option<egui::TextureId>) {
        if !self.draws_buttons() {
            return;
        }
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("eden.window_chrome"),
        ));
        for (button, rect, uv) in self.button_rects() {
            match sheet {
                Some(texture) => {
                    let _shape = painter.image(texture, rect, uv, egui::Color32::WHITE);
                }
                None => self.paint_shape(&painter, button, rect.shrink(1.0)),
            }
        }
    }

    /// The fallback without the sheet: a plain button with its glyph.
    fn paint_shape(&self, painter: &egui::Painter, button: CaptionButton, rect: egui::Rect) {
        let line = egui::Stroke::new(1.5, egui::Color32::from_gray(0xe8));
        let fill = if self.chrome.buttons.pushed(button) {
            egui::Color32::from_rgb(0x2a, 0x36, 0x4a)
        } else {
            egui::Color32::from_rgb(0x46, 0x5a, 0x7a)
        };
        painter.rect_filled(rect, 1.0, fill);
        let g = rect.shrink(rect.width() * 0.28);
        match button {
            CaptionButton::Minimise => {
                painter.line_segment([g.left_bottom(), g.right_bottom()], line);
            }
            CaptionButton::Restore => {
                let back = g.translate(egui::vec2(g.width() * 0.2, -g.height() * 0.2));
                painter.rect_stroke(
                    back.shrink(g.width() * 0.1),
                    0.0,
                    line,
                    egui::StrokeKind::Middle,
                );
                painter.rect_stroke(
                    g.shrink(g.width() * 0.1),
                    0.0,
                    line,
                    egui::StrokeKind::Middle,
                );
            }
            CaptionButton::Close => {
                painter.line_segment([g.left_top(), g.right_bottom()], line);
                painter.line_segment([g.right_top(), g.left_bottom()], line);
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp, reason = "multiples of 10: exact in f32")]
mod tests;
