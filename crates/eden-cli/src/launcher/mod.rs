//! The launcher's `eden-cli` half: what `main` does before
//! the session, and what only the executable may own (the profile cell, the
//! panic hook, the run marker's handle).
//!
//! - [`args`]: the Eden-only arguments, stripped before the client's
//!   grammar.
//! - [`profile`]: the profile this process uses, resolved once, and
//!   the one archive lookup ([`profile::game_dat`]).
//! - [`crash`]: the run marker and the panic hook.
//! - [`back`]: what the phone's Back does on each launcher screen.
//! - [`bypass`]: which starts show the launcher window (a bare start
//!   only).
//! - [`sysfont`]: the launcher's text face, the file Windows maps the
//!   client's `"MS Shell Dlg"` to.
//! - [`wiring`]: the state machine run and its requests carried out.
//! - [`run`]: a bare start's launcher window (`run_launcher`), the
//!   facts of this start (`startup`) and the two game windows it can open
//!   (`ProcessRunners`).
//!
//! The art is drawn. With a game executable the profile names, the
//! classic logo and the folder icon are read from it (`setup::art`,
//! `eden_container::unpack_cmp`) and decoded with `eden_ui::canvas::dxt1`
//! (`ProcessRunners::read_art`). Without one, the window draws the stripes
//! and Eden's text header.

pub(crate) mod args;
pub(crate) mod back;
pub(crate) mod bypass;
pub(crate) mod crash;
#[cfg(target_os = "android")]
mod gpu_present;
pub(crate) mod profile;
pub(crate) use eden_base::redact;
pub(crate) mod sysfont;
pub(crate) mod wiring;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use eden_client::setup::machine::{
    Defaults, EarlierEden, EarlierFile, Finding, FoundExe, ProfileFacts, RunMarker, SetupKind,
    Startup, code,
};
use eden_client::setup::marker::Previous;
use eden_client::setup::profile::{
    CONTAINER_DIR, PORTABLE_DIR, Profile, holds_container, legacy_dir,
};
use eden_client::setup::{cache, import};
use eden_platform::picker::PickKind;

use args::EdenArgs;
use eden_client::setup::settings::{LauncherFlag, PathKey, SETTINGS_FILE, Settings};
use eden_link::net::LauncherPick;
use eden_platform::{
    CloseDecision, FrameOutput, GameKeyboard, GameStart, LauncherConfig, SurfaceHandler,
    SurfaceSize, WindowTarget,
};
pub(crate) use profile::FILE_MANAGER;

/// A game window's handler and the tokio runtime its loads are bound to,
/// entered around each of its calls, as `run_map_explorer` and
/// `shell::run` hold theirs across `eden_platform::run`. The handler is
/// declared first, then the on-demand session or the archive's missing files,
/// so all drop before the runtime their transport is bound to.
pub(crate) struct Entered<H> {
    handler: H,
    on_demand: Option<eden_client::setup::download::OnDemandSession>,
    gaps: Option<eden_client::setup::gaps::ArchiveGaps>,
    runtime: Option<tokio::runtime::Runtime>,
}

impl<H> Entered<H> {
    /// `handler` over `runtime` (`None`: no runtime, as `shell::run` allows).
    pub(crate) fn new(runtime: Option<tokio::runtime::Runtime>, handler: H) -> Self {
        Self {
            handler,
            on_demand: None,
            gaps: None,
            runtime,
        }
    }

    /// Keeps `session` (the container served on demand) for the window's
    /// life.
    pub(crate) fn keeping(
        mut self,
        session: Option<eden_client::setup::download::OnDemandSession>,
    ) -> Self {
        self.on_demand = session;
        self
    }

    /// Keeps `gaps` (the archive's missing files) for the window's life.
    pub(crate) fn filling(mut self, gaps: Option<eden_client::setup::gaps::ArchiveGaps>) -> Self {
        self.gaps = gaps;
        self
    }
}

/// Each call runs inside `runtime.enter()`: the guard borrows the runtime
/// field, the call the handler field.
impl<H: SurfaceHandler> SurfaceHandler for Entered<H> {
    fn surface_ready(&mut self, window: Arc<WindowTarget>, size: SurfaceSize) {
        let _entered = self.runtime.as_ref().map(tokio::runtime::Runtime::enter);
        self.handler.surface_ready(window, size);
    }

    fn surface_resized(&mut self, size: SurfaceSize) {
        let _entered = self.runtime.as_ref().map(tokio::runtime::Runtime::enter);
        self.handler.surface_resized(size);
    }

    fn frame(&mut self, input: egui::RawInput) -> FrameOutput {
        let _entered = self.runtime.as_ref().map(tokio::runtime::Runtime::enter);
        self.handler.frame(input)
    }

    fn tick(&mut self) -> std::time::Duration {
        let _entered = self.runtime.as_ref().map(tokio::runtime::Runtime::enter);
        self.handler.tick()
    }

    fn close_requested(&mut self) -> CloseDecision {
        let _entered = self.runtime.as_ref().map(tokio::runtime::Runtime::enter);
        self.handler.close_requested()
    }

    fn exiting(&mut self) {
        let _entered = self.runtime.as_ref().map(tokio::runtime::Runtime::enter);
        self.handler.exiting();
    }

    fn window_state(&mut self, state: eden_platform::OsWindowState) {
        self.handler.window_state(state);
    }

    fn keyboard_captured(&self) -> bool {
        let _entered = self.runtime.as_ref().map(tokio::runtime::Runtime::enter);
        self.handler.keyboard_captured()
    }

    fn game_keyboard(&mut self, event: GameKeyboard) {
        let _entered = self.runtime.as_ref().map(tokio::runtime::Runtime::enter);
        self.handler.game_keyboard(event);
    }

    fn gamepad(&mut self, events: &[eden_platform::gamepad::PadEvent]) {
        let _entered = self.runtime.as_ref().map(tokio::runtime::Runtime::enter);
        self.handler.gamepad(events);
    }

    fn camera_press(&self, button: egui::PointerButton) -> bool {
        let _entered = self.runtime.as_ref().map(tokio::runtime::Runtime::enter);
        self.handler.camera_press(button)
    }

    // Each method with a default forwards too: a default here would hide the
    // handler's own (Android: the mute and the marker on suspend, the
    // surface rebuild on restore, the session service, the touch rules).
    fn surface_suspended(&mut self) {
        let _entered = self.runtime.as_ref().map(tokio::runtime::Runtime::enter);
        self.handler.surface_suspended();
    }

    fn session_live(&self) -> bool {
        self.handler.session_live()
    }

    fn surface_restored(&mut self, window: Arc<WindowTarget>, size: SurfaceSize) {
        let _entered = self.runtime.as_ref().map(tokio::runtime::Runtime::enter);
        self.handler.surface_restored(window, size);
    }

    fn touch_stick_at(&self, pos: [f32; 2], size: SurfaceSize) -> bool {
        self.handler.touch_stick_at(pos, size)
    }

    fn touch_camera_at(&self, pos: [f32; 2], size: SurfaceSize) -> bool {
        self.handler.touch_camera_at(pos, size)
    }
}

/// The process side of the launcher: the two game windows, the OS
/// dialogs (`rfd`, in `eden-platform`), the clipboard, the re-exec, the file
/// manager and the ending record.
struct ProcessRunners {
    clipboard: eden_platform::SystemClipboard,
    /// Another Eden held this profile's run marker at start (`5115`).
    profile_in_use: bool,
}

impl std::fmt::Debug for ProcessRunners {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProcessRunners").finish_non_exhaustive()
    }
}

impl wiring::Runners for ProcessRunners {
    fn preflight(&mut self, profile: &ProfileFacts) -> Vec<Finding> {
        use eden_client::setup::preflight::{Inputs, run};
        let exe = profile
            .game_exe
            .as_ref()
            .map(|e| e.path.clone())
            .or_else(|| profile.game_dat.as_deref().map(crate::ui_demo::game_exe));
        let show = |path: &Path| crash::redact(&path.display().to_string(), profile::process_env);
        run(&Inputs {
            profile,
            exe: exe.as_deref(),
            newest_known_build: eden_link::game::NEWEST_KNOWN_BUILD,
            profile_in_use: self.profile_in_use,
            show: &show,
        })
    }

    fn start_login_reads(&mut self, game_dat: &Path, exe: &Path) {
        // The variable would win over the launcher's archive.
        if std::env::var_os(crate::GAME_DAT_ENV).is_none() {
            crate::ui_pregame::start_login_reads(game_dat.to_path_buf(), exe);
        }
    }

    fn end_login_reads(&mut self) {
        crate::ui_pregame::end_login_reads();
    }

    fn explorer(&mut self, game_dat: Option<PathBuf>) -> Result<GameStart, String> {
        profile::hand_over_game_dat(game_dat);
        crate::explorer_game()
    }

    fn live(&mut self, pick: LauncherPick, game_dat: Option<PathBuf>) -> Result<GameStart, String> {
        profile::hand_over_game_dat(game_dat);
        crate::shell::launched_live(pick)
    }

    /// The permit through the tree's one
    /// mint (`ui_flow::live::live_permit`), then the container joined to the
    /// file service inside a runtime of the job's own, kept until the chain
    /// closes; all on the job's thread.
    fn download(
        &mut self,
        container: &Path,
        pick: LauncherPick,
    ) -> eden_client::setup::download::DownloadJob {
        eden_client::setup::download::DownloadJob::start(live_chain(container, pick))
    }

    fn repair(
        &mut self,
        container: &Path,
        pick: LauncherPick,
        damaged: Vec<eden_core::AssetId>,
    ) -> eden_client::setup::download::DownloadJob {
        let chain = live_chain(container, pick);
        eden_client::setup::download::DownloadJob::start_repair(chain, damaged)
    }

    fn fetch_exe(
        &mut self,
        container: &Path,
        pick: LauncherPick,
    ) -> eden_client::setup::download::ExeJob {
        eden_client::setup::download::ExeJob::start(live_chain(container, pick))
    }

    fn free_bytes(&mut self, path: &Path) -> Option<u64> {
        free_bytes(path)
    }

    fn pick(&mut self, kind: PickKind, start: Option<&Path>) -> Option<PathBuf> {
        let title = match kind {
            PickKind::Folder => "Choose a folder",
            PickKind::GameFile => "Choose Gw.dat or Gw.exe",
            PickKind::AnyFile => "Choose the key file",
            PickKind::TexturePack => "Add a texture pack",
            PickKind::Zip => "Choose a backup",
        };
        eden_platform::picker::pick(kind, title, start)
    }

    fn paste(&mut self) -> Option<String> {
        eden_platform::Clipboard::read(&mut self.clipboard)
    }

    fn copy(&mut self, text: String) {
        eden_platform::Clipboard::write(&mut self.clipboard, text);
    }

    fn relaunch(&mut self, args: &[std::ffi::OsString]) -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        relaunch_command(&exe, args, std::env::vars_os().map(|(name, _)| name))
            .spawn()
            .map(drop)
            .map_err(|e| e.to_string())
    }

    fn open_folder(&mut self, dir: &Path) -> Result<(), String> {
        std::process::Command::new(FILE_MANAGER)
            .arg(dir)
            .spawn()
            .map(drop)
            .map_err(|e| e.to_string())
    }

    fn session_mark(&mut self) -> u64 {
        crate::exit_log::mark()
    }

    fn session_failure(&mut self, mark: u64) -> Option<String> {
        crate::exit_log::recorded_since(mark)
    }

    fn read_art(&mut self, exe: &Path) -> Option<eden_ui::canvas::launcher::LauncherArt> {
        let bytes = match std::fs::read(exe) {
            Ok(bytes) => bytes,
            Err(error) => {
                crate::report(&format_args!(
                    "launcher: no art, {}: {error}",
                    exe.display()
                ));
                return None;
            }
        };
        let art = match eden_client::setup::art::launcher_art(&bytes) {
            Ok(art) => art,
            Err(error) => {
                crate::report(&format_args!("launcher: no art: {error}"));
                return None;
            }
        };
        launcher_art(art)
    }
}

/// The unpacked images decoded with the client's DXT1 rule into the
/// canvas's art; no logo, no art (the icon alone is not drawn without it).
fn launcher_art(
    art: eden_client::setup::art::LauncherArt,
) -> Option<eden_ui::canvas::launcher::LauncherArt> {
    use eden_ui::canvas::dxt1::decode;
    let logo = match art.logo {
        Ok(d) => decode(d.w, d.h, &d.blocks),
        Err(error) => {
            crate::report(&format_args!("launcher: no logo: {error}"));
            None
        }
    }?;
    let folder = art.folder.ok().and_then(|d| decode(d.w, d.h, &d.blocks));
    // The old client's choose-folder shadows.
    let shadows = art.shadows.ok().and_then(|d| decode(d.w, d.h, &d.blocks));
    Some(eden_ui::canvas::launcher::LauncherArt {
        logo,
        folder,
        shadows,
    })
}

/// Restart's process: `exe` with Eden's own `args`, and the
/// environment **without any `EDEN_*` variable**. A bare start had none,
/// and this process writes none of its own (the container order and
/// the Options switches are handed over in memory, not through `set_var`),
/// so the strip only keeps the new start bare should one appear: passed on,
/// one would make the new process skip its launcher, and an
/// `EDEN_DATA_DIR` would override a container this run may have changed, so
/// the re-exec clears it. The
/// new process resolves its own container from `args` (`--profile`,
/// `--container`) and its profile's settings.
pub(crate) fn relaunch_command(
    exe: &Path,
    args: &[std::ffi::OsString],
    env_names: impl IntoIterator<Item = std::ffi::OsString>,
) -> std::process::Command {
    let mut command = std::process::Command::new(exe);
    command.args(args);
    for name in env_names {
        if bypass::is_eden_variable(&name) {
            command.env_remove(&name);
        }
    }
    command
}

/// The install the client registered (`HKCU` then `HKLM`,
/// the client's registry key, value `Path`, the 32-bit view the
/// client reads), as it is stored (the executable or its folder).
#[cfg(windows)]
fn registered_install() -> Option<PathBuf> {
    use winsafe::{HKEY, RegistryValue, co};
    [HKEY::CURRENT_USER, HKEY::LOCAL_MACHINE]
        .into_iter()
        .find_map(|root| {
            match root.RegGetValue(
                Some("Software\\ArenaNet\\Guild Wars"),
                Some("Path"),
                co::RRF::RT_REG_SZ | co::RRF::SUBKEY_WOW6432KEY,
            ) {
                Ok(RegistryValue::Sz(text)) if !text.is_empty() => Some(PathBuf::from(text)),
                _ => None,
            }
        })
}

/// No registry off Windows.
#[cfg(not(any(windows, target_os = "android")))]
fn registered_install() -> Option<PathBuf> {
    None
}

/// Android: the app's shared files folder (`crate::android_shared_dir`), where
/// `adb push` puts the archive.
#[cfg(target_os = "android")]
fn registered_install() -> Option<PathBuf> {
    crate::android_shared_dir().map(Path::to_path_buf)
}

/// The game-files screen's detection:
/// the configured archive, the registered install, and the game's folder under
/// the program-files folders, each once, those holding an archive.
fn detect_installs(configured: Option<&Path>) -> Vec<eden_client::setup::machine::DetectedInstall> {
    let mut candidates: Vec<PathBuf> = configured.map(Path::to_path_buf).into_iter().collect();
    candidates.extend(registered_install());
    for var in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(dir) = profile::process_env(var).filter(|v| !v.is_empty()) {
            candidates.push(PathBuf::from(dir).join("Guild Wars"));
        }
    }
    let mut found: Vec<eden_client::setup::machine::DetectedInstall> = Vec::new();
    for candidate in candidates {
        if let Some(install) = wiring::detect_install(&candidate)
            && !found.iter().any(|f| f.game_dat == install.game_dat)
        {
            found.push(install);
        }
    }
    found
}

/// The last start's run marker, as the problem screen shows it (`5108`, `5112`). Its last
/// `eden-exit.log` line is not passed: `crash::start` has just written its
/// own report there, which would stand in for the panic message.
fn run_marker(previous: &Previous) -> Option<RunMarker> {
    match previous {
        Previous::Ended(_) if previous.code() == Some(code::GRAPHICS_STEP) => {
            Some(RunMarker::GraphicsStep)
        }
        Previous::Ended(_) => Some(RunMarker::Crashed { last_exit: None }),
        Previous::Clean | Previous::Live(_) => None,
    }
}

/// Free bytes for this user on the volume holding `path`
/// (its nearest existing folder), through winsafe's `GetDiskFreeSpaceEx`.
#[cfg(windows)]
fn free_bytes(path: &Path) -> Option<u64> {
    let dir = path.ancestors().find(|a| a.is_dir())?;
    let mut free = 0_u64;
    winsafe::GetDiskFreeSpaceEx(Some(&dir.to_string_lossy()), Some(&mut free), None, None)
        .ok()
        .map(|()| free)
}

/// Not measured off Windows (no dependency for it): the wiring reports the
/// download as unchecked and starts it.
#[cfg(not(windows))]
fn free_bytes(_path: &Path) -> Option<u64> {
    None
}

/// The container joined to the file service, opened on the job's thread: the permit through
/// the tree's one mint (`ui_flow::live::live_permit`), inside a runtime of the job's own,
/// kept until the chain closes.
fn live_chain(container: &Path, pick: LauncherPick) -> eden_client::setup::download::OpenChain {
    use eden_client::setup::machine::Problem;
    let container = container.to_path_buf();
    let failed = |what: &str, error: &dyn std::fmt::Display| Problem {
        code: code::SESSION_ERROR,
        message: format!("The download could not start: {what} ({error})."),
    };
    Box::new(move || {
        let permit =
            crate::ui_flow::live::live_permit(eden_link::net::LiveSelection::Launcher(pick))
                .map_err(|e| failed("the file service did not allow it", &e))?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("eden-net")
            .build()
            .map_err(|e| failed("Eden could not start its network threads", &e))?;
        let handle = runtime.handle().clone();
        let _entered = handle.enter();
        eden_client::setup::download::open_live(&container, &permit, Box::new(runtime))
    })
}

/// `path` as a game executable Eden reads (its build), or `None`.
pub(crate) fn found_exe(path: &Path) -> Option<FoundExe> {
    eden_client::session::ExeLinkInputs::from_exe(path)
        .ok()
        .map(|inputs| FoundExe {
            build: inputs.build_id(),
            path: path.to_path_buf(),
        })
}

/// The container's game program, stored as a file under `root` (`game_exe::from_container`).
pub(crate) fn container_exe(container: &Path, root: &Path) -> Option<FoundExe> {
    if !holds_container(container) {
        return None;
    }
    crate::game_exe::from_container(Some(container), root).and_then(|path| found_exe(&path))
}

/// The profile's facts, or `None` while it is not set up. **Set up** means
/// `[data] source` is recorded (the data-source screen's Next; the machine marks a profile
/// configured at the account-folders screen's OK, which writes nothing, so the file's nearest
/// witness is the data-source screen's key).
fn profile_facts(profile: &Profile, settings: &Settings) -> Option<ProfileFacts> {
    let source = settings.data_source()?;
    let root = profile.root();
    let kind = if profile.portable_folder().is_some() {
        SetupKind::Portable
    } else {
        SetupKind::Install
    };
    let mut facts = ProfileFacts::defaults(kind, root);
    facts.source = source;
    if let Some((container, _)) = profile::game_data() {
        facts.container = container.to_path_buf();
    }
    facts.container_present = holds_container(&facts.container);
    // The origin the container records.
    if facts.container_present {
        facts.origin = eden_client::setup::download::recorded_origin(&facts.container);
        facts.download_incomplete =
            eden_client::setup::download::download_unfinished(&facts.container, facts.origin);
    }
    if let Some(folder) = profile.portable_folder() {
        facts.container_inside_eden_folder = facts.container.starts_with(folder);
    }
    facts.game_dat = profile
        .game_dat(settings.path(PathKey::GameDat).as_deref())
        .ok()
        .flatten();
    let exe = settings
        .path(PathKey::GameExe)
        .map(|p| root.join(p))
        .or_else(|| facts.game_dat.as_deref().map(crate::ui_demo::game_exe));
    // Else the game program the container holds (the download fetches it first), as every
    // reader resolves it (`game_exe`).
    facts.game_exe = exe
        .and_then(|path| found_exe(&path))
        .or_else(|| container_exe(&facts.container, root));
    if let Some(p) = settings.path(PathKey::Accounts) {
        facts.accounts = root.join(p);
    }
    if let Some(p) = settings.path(PathKey::Logs) {
        facts.logs = root.join(p);
    }
    if let Some(p) = settings.path(PathKey::Captures) {
        facts.captures = root.join(p);
    }
    if let Some(p) = settings.path(PathKey::ObjectiveRuns) {
        facts.objective_runs = root.join(p);
    }
    facts.cache_bytes = cache::size(&cache::cache_dir(root)).bytes;
    facts.skip_launcher = (settings.launcher_flag(LauncherFlag::Skip) == Some(true))
        .then(|| settings.launcher_mode().and_then(wiring::mode_named))
        .flatten();
    Some(facts)
}

/// What the import screen offers: the earlier Eden's files that a new profile at
/// `root` would take, when `legacy` is another folder and `root` has no
/// `eden.toml` yet (`should_offer`).
fn earlier_eden(legacy: &Path, root: &Path) -> Option<EarlierEden> {
    if legacy == root || !import::should_offer(legacy, root) {
        return None;
    }
    let target = import::ImportTarget {
        profile_root: root.to_path_buf(),
        account_root: root.join("Accounts"),
        first_profile: false,
        container_configured: false,
    };
    let files: Vec<EarlierFile> = import::plan(legacy, &target)
        .rows
        .into_iter()
        .map(|row| EarlierFile {
            name: row.entry.name.to_owned(),
            ticked: row.ticked,
        })
        .collect();
    (!files.is_empty()).then(|| EarlierEden {
        folder: legacy.to_path_buf(),
        files,
    })
}

/// The facts of this start (`setup::machine::Startup`), the Eden folder
/// (where the portable marker goes) and the legacy folder (the import screen).
fn startup(previous: &Previous) -> (Startup, PathBuf, Option<PathBuf>) {
    let eden_folder = profile::eden_folder().unwrap_or_default();
    let portable_default = eden_folder.join(PORTABLE_DIR);
    let platform = legacy_dir(profile::process_env).ok();
    let installed = profile::get();
    let (install_root, portable_root) = match installed {
        Some(p) if p.portable_folder().is_some() => (
            platform.clone().unwrap_or_else(|| portable_default.clone()),
            p.root().to_path_buf(),
        ),
        Some(p) => (p.root().to_path_buf(), portable_default),
        None => (
            platform.clone().unwrap_or_else(|| portable_default.clone()),
            portable_default,
        ),
    };
    let present_containers = [
        install_root.join(CONTAINER_DIR),
        portable_root.join(CONTAINER_DIR),
    ]
    .into_iter()
    .chain(profile::game_data().map(|(c, _)| c.to_path_buf()))
    .filter(|c| holds_container(c))
    .collect();
    let earlier = platform
        .as_deref()
        .and_then(|legacy| earlier_eden(legacy, &portable_root));
    let defaults = Defaults {
        install_root,
        portable_root,
        present_containers,
    };
    let settings = installed.and_then(|p| {
        Settings::load(&p.root().join(SETTINGS_FILE)).unwrap_or_else(|error| {
            crate::report(&format_args!(
                "launcher: settings: {error}; starting as unset"
            ));
            None
        })
    });
    let facts = installed
        .zip(settings.as_ref())
        .and_then(|(p, s)| profile_facts(p, s));
    let detected = detect_installs(facts.as_ref().and_then(|f| f.game_dat.as_deref()));
    let startup = Startup {
        eden_version: crate::version::eden_version(),
        newest_known_build: eden_link::game::NEWEST_KNOWN_BUILD,
        developer_switch: None,
        shift_held: eden_platform::shift_held_at_start(),
        developer: false,
        run_marker: run_marker(previous),
        profile: facts,
        defaults,
        earlier_eden: earlier,
        detected,
    };
    (startup, eden_folder, platform)
}

/// A bare start: the launcher window, then the mode the user picks in
/// it, in this process. `previous` is the last start's run marker;
/// `eden_args` Eden's own arguments (Restart passes them again).
pub(crate) fn run(previous: &Previous, eden_args: EdenArgs) -> ExitCode {
    let (startup, eden_folder, legacy) = startup(previous);
    let runners = ProcessRunners {
        clipboard: eden_platform::SystemClipboard::new(),
        profile_in_use: matches!(previous, Previous::Live(_)),
    };
    let wiring = wiring::Wiring::new(startup, runners, eden_folder, legacy, eden_args)
        .with_painter(sysfont::painter());
    let config = LauncherConfig {
        title: "Eden".to_owned(),
        width: eden_ui::canvas::LOGICAL_W,
        height: eden_ui::canvas::LOGICAL_H,
    };
    match eden_platform::run_launcher(&config, wiring) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            crate::report(&format_args!("the launcher window cannot start: {error}"));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use eden_platform::gamepad::PadEvent;
    use eden_platform::{FrameOutput, SurfaceHandler, SurfaceSize, WindowTarget};

    use super::Entered;

    /// Counts the pad events and the suspends it is handed; answers `true`
    /// everywhere.
    #[derive(Default)]
    struct Hosted {
        pads: Arc<AtomicUsize>,
        suspends: Arc<AtomicUsize>,
    }

    impl SurfaceHandler for Hosted {
        fn surface_ready(&mut self, _window: Arc<WindowTarget>, _size: SurfaceSize) {}
        fn surface_resized(&mut self, _size: SurfaceSize) {}
        fn frame(&mut self, _input: egui::RawInput) -> FrameOutput {
            FrameOutput {
                platform_output: egui::PlatformOutput::default(),
                repaint_after: std::time::Duration::MAX,
                exit: false,
                capture_pointer: false,
                window: None,
            }
        }
        fn gamepad(&mut self, events: &[PadEvent]) {
            self.pads.fetch_add(events.len(), Ordering::Relaxed);
        }
        fn surface_suspended(&mut self) {
            self.suspends.fetch_add(1, Ordering::Relaxed);
        }
        fn session_live(&self) -> bool {
            true
        }
        fn touch_stick_at(&self, _pos: [f32; 2], _size: SurfaceSize) -> bool {
            true
        }
        fn touch_camera_at(&self, _pos: [f32; 2], _size: SurfaceSize) -> bool {
            true
        }
    }

    /// The game the launcher hosts gets the pads' events through `Entered`,
    /// and answers for its defaulted methods (Android: the suspend's mute, the
    /// session service, the touch rules). **Fails if** `Entered` drops
    /// `gamepad` or one of them.
    #[test]
    fn the_entered_handler_passes_on_pads_and_defaulted_methods() {
        let hosted = Hosted::default();
        let (pads, suspends) = (Arc::clone(&hosted.pads), Arc::clone(&hosted.suspends));
        let mut entered = Entered::new(None, hosted);
        entered.gamepad(&[PadEvent::Connected { pad: 0 }]);
        assert_eq!(pads.load(Ordering::Relaxed), 1);
        let size = SurfaceSize {
            width: 100,
            height: 100,
        };
        assert!(entered.session_live());
        assert!(entered.touch_stick_at([1.0, 1.0], size));
        assert!(entered.touch_camera_at([90.0, 1.0], size));
        entered.surface_suspended();
        assert_eq!(suspends.load(Ordering::Relaxed), 1);
    }
}
