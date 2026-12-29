//! `EDEN_FLOW=live`: the session flow over the real adapters, refused before
//! anything leaves the process unless every input is in hand and the user
//! granted the permit.
//!
//! **Only `main` runs a live connection.** The order below is the protection,
//! and it is the reason this file exists rather than a line in `ui_flow`:
//!
//! 1. **Every input first** ([`live_sources`], then
//!    `eden_client::session::live_link_config_with`): the client executable
//!    the rest of Eden reads (`crate::game_exe::resolve`: `EDEN_GAME_EXE`, beside
//!    the archive, else Eden's copy of the container's), its build id checked against the
//!    newest build Eden knows ([`check_build`]), its zone table ([`check_zone_table`]), Eden's
//!    system-`Guid` record, and the two OS names. The game header's inputs follow from them
//!    ([`live_game_inputs`]). A live run that could not complete is refused here, before
//!    anything is asked and before any socket or TLS session exists.
//! 2. **Then the user's permit** — `LiveDial::from_selection`, whose
//!    **only** call site in the tree is [`live_permit`] (the live-dial check:
//!    exactly one, in `eden-cli`), asked by [`live_host`] and by
//!    `-image` (`run_image`). It wants the process to be the client and its run
//!    to have selected live (`EDEN_FLOW=live`, `-image`, or the user's Live in
//!    this process's launcher window, [`live_host_for`] with
//!    `LiveSelection::Launcher`).
//! 3. **Then one TCP transport**, lent the permit, shared by the auth and game
//!    links, and the portal client built with the same permit — all with the
//!    **one build id** the account link's configuration carries, so the
//!    portal's `User-Agent`, the auth connect header and the game connect
//!    header cannot disagree.
//!
//! **`CtoA 1`'s names**: retail sends
//! `GetUserNameA` / `GetComputerNameA`. Eden reads the same values from the variables
//! Windows sets from them, `USERNAME` and `COMPUTERNAME`; the user may set
//! [`USER_NAME_ENV`] / [`COMPUTER_NAME_ENV`] instead. Where the system is not
//! Windows they are its login and host names in the form Windows gives, else a
//! neutral word ([`system_names`]): a missing one never stops a login. Neither
//! name, nor the record's path (it holds the user name), is ever logged.
//!
//! Eden-original; no reference-project provenance.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eden_client::servers::{MAX_KEY_FILE_BYTES, Servers, ServersError, ServersInput};
use eden_client::session::flow::{Flow, LinkConfigSource, SystemClock, bootstrap_portal_live};
use eden_client::session::{LinkConfig, LinkConfigError, LiveSources, live_link_config_with};
use eden_client::setup::settings::{SETTINGS_FILE, Settings};
use eden_link::game::{NEWEST_KNOWN_BUILD, PrivateExponent};
use eden_link::net::{
    AUTH_SERVER_PORT, LiveDial, LiveSelection, NetAddress, NetworkError, auth_server_address,
    tcp_transport,
};

use super::adapters::{GameInputs, LinkGame, StreamAuth};
use super::{FlowHost, FlowStartError};

/// Eden writes a character's summary (its place, level, look and armor) when
/// it leaves a place, as the client does
/// (`eden_client::session::own_summary`); `0`: it does not.
const WRITE_SUMMARY_ENV: &str = "EDEN_WRITE_SUMMARY";
/// The user's `CtoA 1` user name, overriding the host's.
pub(crate) const USER_NAME_ENV: &str = "EDEN_LIVE_USER_NAME";
/// The user's `CtoA 1` computer name, overriding the host's.
pub(crate) const COMPUTER_NAME_ENV: &str = "EDEN_LIVE_COMPUTER_NAME";
/// The logon user name Windows sets for every process (`GetUserNameA`'s).
const OS_USER_NAME_ENV: &str = "USERNAME";
/// The `NetBIOS` computer name Windows sets for every process
/// (`GetComputerNameA`'s).
const OS_COMPUTER_NAME_ENV: &str = "COMPUTERNAME";
/// The login name's variables where the system is not Windows, in the order
/// they are read.
const LOGIN_NAME_ENVS: [&str; 3] = [OS_USER_NAME_ENV, "USER", "LOGNAME"];
/// The names sent where the system gives none.
const NO_USER_NAME: &str = "user";
/// See [`NO_USER_NAME`].
const NO_COMPUTER_NAME: &str = "COMPUTER";
/// The most characters of a user name `CtoA 1` carries (fewer than 32 units).
const MAX_USER_NAME: usize = 31;
/// The most characters of a computer name (`GetComputerNameA`'s).
const MAX_COMPUTER_NAME: usize = 15;
/// The system-`Guid` record's name in Eden's local data folder.
const SYSTEM_GUID_FILE: &str = "system-guid.dat";

/// A live source that does not resolve on this machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MissingSource {
    /// Neither `EDEN_GAME_EXE` nor `EDEN_GAME_DAT` names the client.
    Executable,
    /// Eden's local data folder does not resolve.
    DataFolder,
    /// No user name in the environment (Windows).
    UserName,
    /// No computer name in the environment (Windows).
    ComputerName,
}

impl MissingSource {
    /// What a user reads, with what to do (the variables stay in the log: [`Self::text`]).
    const fn user_text(self) -> &'static str {
        match self {
            Self::Executable => {
                "The game program is missing. Resume the game data download, or pick Gw.exe \
                 under Settings and folders."
            }
            Self::DataFolder => "Eden's settings folder cannot be found.",
            Self::UserName => "Windows did not give Eden the user name.",
            Self::ComputerName => "Windows did not give Eden the computer name.",
        }
    }

    /// The developer's line for the log.
    const fn text(self) -> &'static str {
        match self {
            Self::Executable => {
                "the client executable: set EDEN_GAME_DAT (Gw.exe beside it) or EDEN_GAME_EXE"
            }
            Self::DataFolder => {
                "Eden's profile folder for the system Guid record (or pass --profile)"
            }
            Self::UserName => "the user name: USERNAME is not set (or set EDEN_LIVE_USER_NAME)",
            Self::ComputerName => {
                "the computer name: COMPUTERNAME is not set (or set EDEN_LIVE_COMPUTER_NAME)"
            }
        }
    }
}

/// Why the live flow did not start. Kinds, build numbers and fixed text only.
#[derive(Debug)]
pub(crate) enum LiveRefusal {
    /// A source of the live inputs does not resolve.
    Source(MissingSource),
    /// The account link's configuration cannot be assembled.
    LinkInputs(LinkConfigError),
    /// The executable is older than the newest known build: the server would
    /// refuse it at the version gate.
    StaleExecutable {
        /// Its `BuildId()`.
        found: u32,
    },
    /// The executable is newer than any build whose tables Eden knows.
    NewerBuild {
        /// Its `BuildId()`.
        found: u32,
    },
    /// `[servers]` / `-authsrv` is refused (`eden_client::servers`).
    Servers(ServersError),
    /// `eden.toml` or `[servers] key_file` would not read: custom servers
    /// may be set there, so the run does not fall back to retail.
    ServersFile(&'static str),
    /// The game program's zone table did not read: a Play would ask the server for a wrong
    /// game type.
    NoZoneTable,
    /// The user did not grant the permit.
    Permit(NetworkError),
    /// No runtime, or no transport on it.
    Runtime,
}

impl fmt::Display for LiveRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Source(missing) => f.write_str(missing.user_text()),
            Self::LinkInputs(error) => write!(f, "live is refused before any dial: {error}"),
            Self::StaleExecutable { found } => write!(
                f,
                "live tries anyway: the client executable is build {found}, older than build \
                 {NEWEST_KNOWN_BUILD}, so the server may refuse it at the version gate; let \
                 retail patch it, or point EDEN_GAME_EXE at a current Gw.exe"
            ),
            Self::NewerBuild { found } => write!(
                f,
                "live tries anyway: the client executable is build {found}, newer than build \
                 {NEWEST_KNOWN_BUILD}, the newest whose message tables Eden knows"
            ),
            Self::Servers(error) => write!(f, "live is refused before any dial: {error}"),
            Self::ServersFile(what) => write!(
                f,
                "live is refused before any dial: {what} could not be read, so the servers it \
                 may name are unknown"
            ),
            Self::NoZoneTable => f.write_str(
                "The game program's map tables could not be read. Resume the game data \
                 download, or pick Gw.exe under Settings and folders.",
            ),
            Self::Permit(error) => write!(f, "live is refused: no user permit ({error})"),
            Self::Runtime => f.write_str("live is refused: no network runtime"),
        }
    }
}

/// The user and computer names where the system is not Windows: the login
/// name's variables ([`LOGIN_NAME_ENVS`]) and `COMPUTERNAME`, else `host` (the
/// system's host name), as Windows would give them, so the account link takes
/// them: a user name cut to its length; a computer name's first label in upper
/// case, letters, digits and `-` only, cut to its length. A name with nothing
/// left is [`NO_USER_NAME`] / [`NO_COMPUTER_NAME`].
fn system_names(env: &impl Fn(&str) -> Option<String>, host: Option<String>) -> [String; 2] {
    let user = |name: String| -> Option<String> {
        let mut units = 0_usize;
        let name: String = name
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take_while(|c| {
                units = units.saturating_add(c.len_utf16());
                units <= MAX_USER_NAME
            })
            .collect();
        (!name.is_empty()).then_some(name)
    };
    let computer = |name: String| -> Option<String> {
        let label = name.trim().split('.').next().unwrap_or_default();
        let name: String = label
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .take(MAX_COMPUTER_NAME)
            .map(|c| c.to_ascii_uppercase())
            .collect();
        (!name.is_empty()).then_some(name)
    };
    [
        LOGIN_NAME_ENVS
            .into_iter()
            .find_map(|name| user(env(name)?))
            .unwrap_or_else(|| NO_USER_NAME.to_owned()),
        env(OS_COMPUTER_NAME_ENV)
            .and_then(computer)
            .or_else(|| computer(host?))
            .unwrap_or_else(|| NO_COMPUTER_NAME.to_owned()),
    ]
}

/// The system's host name; `None` on Windows and Android, which name the
/// computer in the environment.
fn host_name() -> Option<String> {
    #[cfg(all(unix, not(target_os = "android")))]
    return rustix::system::uname()
        .nodename()
        .to_str()
        .ok()
        .map(str::to_owned);
    #[cfg(not(all(unix, not(target_os = "android"))))]
    None
}

/// The live inputs' sources on this machine: `exe` as resolved, the rest
/// from `env` and `data_file` (module docs). `system`: [`system_names`] where
/// the system is not Windows, in place of the variables Windows sets.
///
/// # Errors
///
/// [`LiveRefusal::Source`] naming the first that does not resolve.
fn live_sources_with(
    exe: Option<PathBuf>,
    env: &impl Fn(&str) -> Option<String>,
    data_file: impl FnOnce(&str) -> Option<PathBuf>,
    system: Option<[String; 2]>,
) -> Result<LiveSources, LiveRefusal> {
    let set = |name: &str| env(name).filter(|value| !value.is_empty());
    let exe = exe.ok_or(LiveRefusal::Source(MissingSource::Executable))?;
    let system_guid_record =
        data_file(SYSTEM_GUID_FILE).ok_or(LiveRefusal::Source(MissingSource::DataFolder))?;
    let [user, computer] = match system {
        Some(names) => names.map(Some),
        None => [set(OS_USER_NAME_ENV), set(OS_COMPUTER_NAME_ENV)],
    };
    let user_name = set(USER_NAME_ENV)
        .or(user)
        .ok_or(LiveRefusal::Source(MissingSource::UserName))?;
    let computer_name = set(COMPUTER_NAME_ENV)
        .or(computer)
        .ok_or(LiveRefusal::Source(MissingSource::ComputerName))?;
    Ok(LiveSources {
        exe,
        system_guid_record,
        user_name,
        computer_name,
    })
}

/// [`live_sources_with`] over the process environment and Eden's local data
/// folder (`crate::launcher::profile`). The executable is the one the rest of Eden
/// reads, in `crate::game_exe::resolve`'s order: `EDEN_GAME_EXE`, beside the archive
/// (`launcher::profile::game_dat`: `EDEN_GAME_DAT`, else `[paths] game_dat`), then Eden's
/// stored copy of the container's (the download's first file), else the archive's. A refusal's
/// developer line goes to the log; the user reads [`LiveRefusal`]'s words.
fn live_sources() -> Result<LiveSources, LiveRefusal> {
    let dat = crate::launcher::profile::game_dat().filter(|dat| !dat.as_os_str().is_empty());
    let exe = crate::game_exe::resolve(dat.as_deref().map(Path::new));
    let env = |name: &str| std::env::var_os(name).and_then(|v| v.into_string().ok());
    let system = (!cfg!(windows)).then(|| system_names(&env, host_name()));
    let sources = live_sources_with(exe, &env, crate::launcher::profile::data_file, system);
    if let Err(LiveRefusal::Source(missing)) = &sources {
        crate::report(&format_args!("live: no source for {}", missing.text()));
    }
    sources
}

/// `-authsrv`'s value, set once by `main` from the parsed command line
/// ([`set_authsrv`]).
static AUTHSRV: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
/// `-portal`'s value, set once by `main` ([`set_portal`]).
static PORTAL: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();

/// The command line's `-portal` (`eden_client::Args::portal`), for every
/// live start of this process. The first call wins.
pub(crate) fn set_portal(value: Option<String>) {
    let _ = PORTAL.set(value);
}

/// The command line's `-authsrv` (`eden_client::Args::authsrv`), for every
/// live start of this process. The first call wins.
pub(crate) fn set_authsrv(value: Option<String>) {
    let _ = AUTHSRV.set(value);
}

/// `-character`'s value for `CtoA 56`, set once by `main`
/// ([`set_login_character`]).
static LOGIN_CHARACTER: std::sync::OnceLock<Option<eden_client::CharacterName>> =
    std::sync::OnceLock::new();

/// The command line's `-character` (`eden_client::Args::login_character`),
/// named in every live login's `CtoA 56` as the client's login does. The
/// first call wins.
pub(crate) fn set_login_character(value: Option<eden_client::CharacterName>) {
    let _ = LOGIN_CHARACTER.set(value);
}

/// `[servers]` of the settings at `root` (the profile; `None`: no profile,
/// so no table) with `authsrv`, as written: the key file read under
/// `MAX_KEY_FILE_BYTES`, relative to `root`.
///
/// # Errors
///
/// [`LiveRefusal::ServersFile`] when the settings or the key file do not
/// read: the run is refused, never retail by default.
fn servers_input(
    authsrv: Option<String>,
    root: Option<&Path>,
) -> Result<ServersInput, LiveRefusal> {
    let settings = match root {
        Some(root) => Settings::load(&root.join(SETTINGS_FILE))
            .map_err(|_| LiveRefusal::ServersFile("eden.toml"))?,
        None => None,
    };
    let table = settings.map_or_default(|s| s.servers());
    let key_file = match (table.key_file, root) {
        (Some(path), Some(root)) => {
            use std::io::Read as _;
            let refused = |_| LiveRefusal::ServersFile("[servers] key_file");
            let cap = u64::try_from(MAX_KEY_FILE_BYTES).unwrap_or(u64::MAX);
            let mut bytes = Vec::new();
            std::fs::File::open(root.join(path))
                .map_err(refused)?
                .take(cap.saturating_add(1))
                .read_to_end(&mut bytes)
                .map_err(refused)?;
            if bytes.len() > MAX_KEY_FILE_BYTES {
                return Err(LiveRefusal::ServersFile("[servers] key_file"));
            }
            Some(bytes)
        }
        (Some(_), None) => return Err(LiveRefusal::ServersFile("[servers] key_file")),
        (None, _) => None,
    };
    Ok(ServersInput {
        authsrv,
        portal_arg: None,
        auth: table.auth,
        portal: table.portal,
        file: table.file,
        key: table.key,
        key_file,
    })
}

/// At start, before any asset source exists: `[servers] file`, checked with
/// the rest of the table, named to the asset download
/// (`Servers::install_file_hosts`). A refused table names nothing and is
/// reported; a live start then refuses with the same text ([`live_servers`]).
pub(crate) fn install_file_servers() {
    match live_servers() {
        Ok(servers) => {
            if servers.install_file_hosts() {
                super::report(&format_args!(
                    "servers: files come from {} custom host(s) ([servers] file)",
                    servers.file().len()
                ));
            }
        }
        Err(refusal) => super::report(&format_args!(
            "servers: {refusal}; no custom file server is used"
        )),
    }
}

/// The servers this run dials: retail, or `[servers]` / `-authsrv` / `-portal` checked
/// (`Servers::resolve`: a custom host without a key, or a custom key for a
/// retail host, is refused here, before anything else is read).
fn live_servers() -> Result<Servers, LiveRefusal> {
    let authsrv = AUTHSRV.get().cloned().flatten();
    let root = crate::launcher::profile::get().map(eden_client::setup::profile::Profile::root);
    let input = ServersInput {
        portal_arg: PORTAL.get().cloned().flatten(),
        ..servers_input(authsrv, root)?
    };
    Servers::resolve(&input).map_err(LiveRefusal::Servers)
}

/// Eden's own reconnect record file's name in the profile.
const RECONNECT_FILE: &str = "reconnect.dat";

/// The reconnect record's store. On the client's archive (a named one,
/// `launcher::profile::game_dat`) it is that archive's file 11, as the client
/// keeps it; on Eden's own container it is Eden's record file
/// ([`RECONNECT_FILE`] in the profile). `None` (memory only) when neither
/// resolves.
fn reconnect_store() -> Option<Box<dyn eden_client::session::reconnect_data::LocalRecord>> {
    use eden_client::session::reconnect_data::{FileRecord, GAME_DAT_FILE_ID, GameDatRecord};
    if let Some(dat) = crate::launcher::profile::game_dat() {
        return Some(Box::new(GameDatRecord::new(dat, GAME_DAT_FILE_ID)));
    }
    let path = crate::launcher::profile::data_file(RECONNECT_FILE)?;
    Some(Box::new(FileRecord::new(path)))
}

/// A Play's game type comes from the program's zone table (`CtoA 41`): with no table
/// (`zones` 0) every Play would ask for a wrong one, which the server refuses and then
/// closes the account link. Refused before any dial.
///
/// # Errors
///
/// [`LiveRefusal::NoZoneTable`].
const fn check_zone_table(zones: usize) -> Result<(), LiveRefusal> {
    if zones == 0 {
        Err(LiveRefusal::NoZoneTable)
    } else {
        Ok(())
    }
}

/// The executable's build against the newest Eden knows: older may be a
/// version-gate reset at the server, newer has unknown tables. The caller warns
/// with the mismatch and goes on.
///
/// # Errors
///
/// [`LiveRefusal::StaleExecutable`] or [`LiveRefusal::NewerBuild`],
/// the warning's text.
const fn check_build(build_id: u32) -> Result<(), LiveRefusal> {
    if build_id < NEWEST_KNOWN_BUILD {
        Err(LiveRefusal::StaleExecutable { found: build_id })
    } else if build_id > NEWEST_KNOWN_BUILD {
        Err(LiveRefusal::NewerBuild { found: build_id })
    } else {
        Ok(())
    }
}

/// The game connect's inputs for a live run: the account link's build id
/// and key blob (the client passes its one embedded key blob to both
/// links, `adapters::GameInputs::key_blob`) and a fresh exponent per connect.
/// The header's two unknowns are flow state (`adapters` module docs).
fn live_game_inputs(config: &LinkConfig) -> GameInputs {
    GameInputs {
        build_id: config.build_id,
        key_blob: config.key_blob,
        exponent: Box::new(|| PrivateExponent::random().ok()),
    }
}

/// The user's permit for this run, for the live `selection` it made: the
/// tree's one `LiveDial::from_selection` call (module docs, step 2).
///
/// # Errors
///
/// `DialRefused` with `NotTheClient` or `NotSelected`.
pub(crate) fn live_permit(selection: LiveSelection) -> Result<LiveDial, NetworkError> {
    LiveDial::from_selection(selection)
}

/// The live flow on its worker (module docs for the order), for
/// `EDEN_FLOW=live`.
///
/// # Errors
///
/// [`FlowStartError::Live`].
pub(crate) fn live_host() -> Result<FlowHost, FlowStartError> {
    live_host_for(LiveSelection::LiveFlow)
}

/// What is custom in `[servers]` / `-authsrv`, said once per live start (hosts, never the key).
fn report_custom_servers(servers: &Servers, custom_key: bool) {
    if servers.is_retail() {
        return;
    }
    super::report(&format_args!(
        "live: custom servers: auth {}, portal {}, key {}",
        servers.auth().map_or("retail", |a| a.host()),
        servers.portal().map_or("retail", |p| p.host()),
        if custom_key {
            "custom"
        } else {
            "the executable's"
        },
    ));
    if !servers.file().is_empty() {
        super::report(&format_args!(
            "live: custom file servers: {} host(s)",
            servers.file().len()
        ));
    }
    if let Some(note) = servers.portal_certificate_note() {
        super::report(&format_args!("live: WARNING: {note}"));
    }
    if let Some(note) = servers.portal_plain_http_note() {
        super::report(&format_args!("live: WARNING: {note}"));
    }
}
/// [`live_host`] for the run's `selection`: `EDEN_FLOW=live`'s, or the
/// launcher window's pick (`LiveSelection::Launcher`). The
/// order is the same; only the permit's selection differs.
///
/// # Errors
///
/// [`FlowStartError::Live`].
pub(crate) fn live_host_for(selection: LiveSelection) -> Result<FlowHost, FlowStartError> {
    let servers = live_servers()?;
    let key = servers.custom_key().cloned();
    let sources = live_sources()?;
    let program = crate::ui_pregame::FileState::now(&sources.exe);
    let first = live_link_config_with(&sources, key.as_ref()).map_err(LiveRefusal::LinkInputs)?;
    let build_id = first.build_id;
    if let Some(program) = program {
        crate::options::note_client_build(program, build_id);
    }
    if let Err(mismatch) = check_build(build_id) {
        tracing::warn!(build_id, "{mismatch}");
        super::report(&format_args!("{mismatch}"));
    }
    let game_inputs = live_game_inputs(&first);
    drop(first);
    crate::start_clock::lap("game program");
    // The tables of the same program (`crate::game_exe::program`).
    let zones = crate::maps_hud::map_tables().zones.len();
    if let Err(refusal) = check_zone_table(zones) {
        crate::report(&format_args!("live: no zone table in the game program"));
        return Err(refusal.into());
    }
    crate::start_clock::lap("map tables");
    tracing::info!(
        build_id,
        "live: every input has a source; asking for the user's permit"
    );

    let permit = live_permit(selection).map_err(LiveRefusal::Permit)?;

    let runtime = crate::pregame_runtime().ok_or(LiveRefusal::Runtime)?;
    let transport = {
        let _entered = runtime.enter();
        tcp_transport(Some(&permit)).map_err(|_| LiveRefusal::Runtime)?
    };
    // Retail unless `[servers]` / `-authsrv` says
    // otherwise; what is custom is said in the run's log (hosts, never the key).
    let auth_address = servers.auth().map_or_else(auth_server_address, |auth| {
        NetAddress::new(
            auth.host().to_owned(),
            auth.port().unwrap_or(AUTH_SERVER_PORT),
        )
    });
    report_custom_servers(&servers, key.is_some());

    let portal = bootstrap_portal_live(servers.portal_hosts(), &permit, build_id);
    // The trader quotes' fetcher (opens nothing; fetches
    // only behind `EdenTraderValueForMats`, off), through eden-web,
    // so it takes no permit.
    crate::trader_quotes::install(runtime.handle());
    crate::material_prices::install(runtime.handle());
    // The drivers the session owns (no globals), held by its host.
    // GWToolbox's trade feed among them: it opens nothing until
    // `EdenTradeFeedKamadan` / `EdenTradeFeedAscalon` (off) want its socket.
    let web_feeds = crate::web_feeds::host::WebFeeds::live(runtime.handle());
    // `/hom`'s fetcher (opens nothing; fetches only on the
    // player's typed `/hom`).
    crate::web_cmds::install(eden_link::hom::HomFetcher::live(build_id, &permit));
    let auth = StreamAuth::new(Arc::clone(&transport), auth_address);
    // The file's journal (when set), then the Packet Logger's.
    // The map-files sweep writes no journal file (`crate::map_files_live`).
    let sweep = crate::map_files_live::sweep_requested();
    let file_journal = (!sweep).then(super::journal::from_env).flatten();
    let journal = Some(crate::packet_tap::sink(file_journal, build_id));
    let game = LinkGame::new(transport, runtime.handle().clone(), game_inputs)
        .with_journal(journal.clone());
    let chat = game.chat_inbox();
    let party = game.party_inbox();
    let skills = game.skill_inbox();
    let buffs = game.buff_inbox();
    let items = game.item_inbox();
    let world = game.session_world();
    // The same sources as `first`: one executable, so one build id per
    // process; the record written by `first` is read back unchanged.
    // `-character` rides every login's `CtoA 56`.
    let character = LOGIN_CHARACTER.get().and_then(Option::as_ref);
    let source: LinkConfigSource = Box::new(move || {
        live_link_config_with(&sources, key.as_ref()).map(|config| {
            let mut config = config.with_login_character(character);
            // `CtoA 35` names the MOTD this install holds.
            config.motd_crc = crate::motd_cache::crc();
            config
        })
    });
    // `CtoA 41`'s game type is the played zone's (the resolved game program's table,
    // checked above).
    let mut flow = Flow::new(portal, auth, game, SystemClock, source)
        .with_zone_kinds(crate::maps_hud::map_tables().zone_kinds())
        .with_language(u32::from(crate::options::start_language().0));
    // The map-files sweep leaves the characters where they were.
    if !sweep && writes_summary(std::env::var_os(WRITE_SUMMARY_ENV).as_deref()) {
        flow = flow.with_summary_write();
    }
    // Nor a reconnect record.
    if let Some(store) = reconnect_store().filter(|_| !sweep) {
        flow = flow.with_reconnect_persist(eden_client::session::flow::ReconnectPersist {
            store,
            build_id,
            minutes: Box::new(eden_client::session::reconnect_data::minutes_since_2001_now),
        });
    }
    if let Some(sink) = journal {
        flow = flow.with_journal(sink);
    }
    FlowHost::spawn(flow, Some(runtime), world)
        .map(|host| {
            host.with_chat(chat)
                .with_party(party)
                .with_skills(skills)
                .with_buffs(buffs)
                .with_items(items)
                .with_web_feeds(web_feeds)
        })
        .map_err(FlowStartError::Worker)
}

impl From<LiveRefusal> for FlowStartError {
    fn from(refusal: LiveRefusal) -> Self {
        Self::Live(refusal)
    }
}

/// Whether summaries are written with [`WRITE_SUMMARY_ENV`] at `value`.
fn writes_summary(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_none_or(|value| value != "0")
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{
        LiveRefusal, MissingSource, NEWEST_KNOWN_BUILD, check_build, check_zone_table,
        live_sources_with, system_names, writes_summary,
    };

    /// Summaries are written unless they are switched off.
    ///
    /// Fails when summaries are off without the variable, or `0` is not read.
    #[test]
    fn summaries_are_written_unless_switched_off() {
        assert!(writes_summary(None));
        assert!(writes_summary(Some("1".as_ref())));
        assert!(!writes_summary(Some("0".as_ref())));
    }

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
        }
    }

    #[allow(
        clippy::unnecessary_wraps,
        reason = "the resolver shape live_sources_with takes"
    )]
    fn data_file(name: &str) -> Option<PathBuf> {
        Some(PathBuf::from("data").join(name))
    }

    #[allow(
        clippy::unnecessary_wraps,
        reason = "the resolved executable live_sources_with takes"
    )]
    fn exe() -> Option<PathBuf> {
        Some(PathBuf::from("gw/Gw.exe"))
    }

    /// No zone table in the game program: Live is refused with plain words before any
    /// dial, never a Play with game type 0 (the server refuses it and closes the account
    /// link). Fails when the check passes an empty table.
    #[test]
    fn live_is_refused_without_the_zone_table() {
        let refused = check_zone_table(0).expect_err("no table");
        assert!(matches!(refused, LiveRefusal::NoZoneTable));
        let shown = refused.to_string();
        assert!(
            shown.starts_with("The game program's map tables"),
            "{shown}"
        );
        assert!(check_zone_table(900).is_ok());
    }

    /// A missing source reads to a user as plain words with what to do; the variables stay
    /// in the log's line. Fails when a variable name shows on the problem screen.
    #[test]
    fn a_missing_source_reads_as_plain_words() {
        let all = [
            MissingSource::Executable,
            MissingSource::DataFolder,
            MissingSource::UserName,
            MissingSource::ComputerName,
        ];
        for missing in all {
            let shown = LiveRefusal::Source(missing).to_string();
            assert!(
                !shown.contains("EDEN_") && !shown.contains("NAME"),
                "{shown}"
            );
            assert!(
                missing.text().contains("EDEN_") || missing.text().contains("--profile"),
                "the log keeps what to set"
            );
        }
        assert_eq!(
            LiveRefusal::Source(MissingSource::Executable).to_string(),
            "The game program is missing. Resume the game data download, or pick Gw.exe \
             under Settings and folders."
        );
    }

    /// The record in the data folder, and the host's names unless the user
    /// set others.
    #[test]
    fn the_sources_are_the_record_and_the_hosts_names() {
        let host = env(&[("USERNAME", "host-user"), ("COMPUTERNAME", "HOST-PC")]);
        let sources = live_sources_with(exe(), &host, data_file, None).expect("all resolve");
        assert_eq!(sources.exe, PathBuf::from("gw/Gw.exe"));
        assert_eq!(
            sources.system_guid_record,
            PathBuf::from("data").join("system-guid.dat")
        );
        assert_eq!(
            (sources.user_name.as_str(), sources.computer_name.as_str()),
            ("host-user", "HOST-PC")
        );

        let owner = env(&[
            ("USERNAME", "host-user"),
            ("COMPUTERNAME", "HOST-PC"),
            ("EDEN_LIVE_USER_NAME", "chosen"),
            ("EDEN_LIVE_COMPUTER_NAME", "CHOSEN-PC"),
        ]);
        let sources = live_sources_with(exe(), &owner, data_file, None).expect("all resolve");
        assert_eq!(
            (sources.user_name.as_str(), sources.computer_name.as_str()),
            ("chosen", "CHOSEN-PC")
        );
    }

    /// Where the system is not Windows, each source of the two names in its
    /// order, then the neutral words: none is ever missing, and each has the
    /// form the account link takes. The user's own choice still wins. **Fails
    /// if** a source is not read, a raw host name goes through, or a machine
    /// that names nothing is refused.
    #[test]
    fn a_system_without_the_windows_names_still_logs_in() {
        type Pairs = &'static [(&'static str, &'static str)];
        let cases: [(Pairs, Option<&str>, [&str; 2]); 7] = [
            (&[], None, ["user", "COMPUTER"]),
            (
                &[("USER", " "), ("LOGNAME", "b")],
                Some("..."),
                ["b", "COMPUTER"],
            ),
            (
                &[("USER", "a"), ("LOGNAME", "b")],
                Some("my-laptop.example.invalid"),
                ["a", "MY-LAPTOP"],
            ),
            (
                &[("USERNAME", "w"), ("USER", "a"), ("COMPUTERNAME", "Named")],
                Some("host"),
                ["w", "NAMED"],
            ),
            (
                &[],
                Some("a_very_long-host-name"),
                ["user", "AVERYLONG-HOST-"],
            ),
            (&[], Some("\u{fc}n\u{ef}"), ["user", "N"]),
            (
                &[("USER", "abcdefghijklmnopqrstuvwxyz0123456789")],
                Some("\u{30db}"),
                ["abcdefghijklmnopqrstuvwxyz01234", "COMPUTER"],
            ),
        ];
        for (pairs, host, want) in cases {
            let names = system_names(&env(pairs), host.map(str::to_owned));
            assert_eq!(names, want, "{pairs:?} {host:?}");
            let sources = live_sources_with(exe(), &env(pairs), data_file, Some(names))
                .expect("never refused");
            assert_eq!([sources.user_name, sources.computer_name], want);
        }
        let chosen = env(&[
            ("USER", "a"),
            ("EDEN_LIVE_USER_NAME", "chosen"),
            ("EDEN_LIVE_COMPUTER_NAME", "CHOSEN-PC"),
        ]);
        let names = system_names(&chosen, Some("host".to_owned()));
        let sources = live_sources_with(exe(), &chosen, data_file, Some(names)).expect("resolves");
        assert_eq!(
            [sources.user_name, sources.computer_name],
            ["chosen", "CHOSEN-PC"]
        );
    }

    /// Each missing source is its own named refusal, before anything is read.
    #[test]
    fn a_missing_source_is_named() {
        let refused = |exe: Option<PathBuf>, pairs: &'static [(&'static str, &'static str)]| {
            match live_sources_with(exe, &env(pairs), data_file, None) {
                Err(LiveRefusal::Source(missing)) => missing,
                other => panic!("expected a missing source, got {other:?}"),
            }
        };
        assert_eq!(refused(None, &[]), MissingSource::Executable);
        assert_eq!(refused(exe(), &[]), MissingSource::UserName);
        assert_eq!(
            refused(exe(), &[("USERNAME", "u")]),
            MissingSource::ComputerName
        );
        let no_folder = live_sources_with(exe(), &env(&[]), |_| None, None);
        assert!(matches!(
            no_folder,
            Err(LiveRefusal::Source(MissingSource::DataFolder))
        ));
    }

    /// Only the newest known build passes without a warning; the warnings name
    /// both builds, say the run goes on, and never a host.
    #[test]
    fn only_the_newest_known_build_goes_live_without_a_warning() {
        assert!(check_build(NEWEST_KNOWN_BUILD).is_ok());
        let stale = check_build(NEWEST_KNOWN_BUILD - 1).expect_err("older");
        assert!(matches!(stale, LiveRefusal::StaleExecutable { .. }));
        let text = stale.to_string();
        assert!(text.contains(&NEWEST_KNOWN_BUILD.to_string()), "{text}");
        assert!(text.contains("tries anyway"), "{text}");
        assert!(!text.to_lowercase().contains("arenanet"), "{text}");
        assert!(matches!(
            check_build(NEWEST_KNOWN_BUILD + 1),
            Err(LiveRefusal::NewerBuild { .. })
        ));
    }

    /// The system `Guid` record is per profile. Through
    /// `live_sources_with` and the resolver `live_sources` hands it
    /// (`launcher::profile::data_file`, whose profile arm is
    /// `Profile::file`): two profiles give two records, each under its root.
    ///
    /// Fails when `live_sources_with` asks for another name than
    /// `SYSTEM_GUID_FILE`.
    #[test]
    fn each_profile_gets_its_own_system_guid_record() {
        let host = env(&[("USERNAME", "host-user"), ("COMPUTERNAME", "HOST-PC")]);
        let base = std::env::temp_dir().join("eden-live-guid");
        let exe_dir = base.join("exe");
        let records: Vec<PathBuf> = ["a", "b"]
            .into_iter()
            .map(|name| {
                let root = base.join(name);
                let profile =
                    eden_client::setup::profile::resolve_profile(Some(&root), &exe_dir, |_| None)
                        .expect("an absolute --profile");
                let record = live_sources_with(exe(), &host, |file| Some(profile.file(file)), None)
                    .expect("resolves")
                    .system_guid_record;
                assert_eq!(record, root.join("system-guid.dat"));
                record
            })
            .collect();
        assert_ne!(records[0], records[1], "two profiles, two records");
    }
}
