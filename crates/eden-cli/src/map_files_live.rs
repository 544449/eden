//! The map id <-> map file join on a live game link (`eden_client::map_content::files`):
//! every live session records the
//! pairs its links report into `<profile>/cache/map-files.tsv`, and
//! `EDEN_MAP_FILES_SWEEP=1` beside `EDEN_FLOW=live` runs the headless sweep
//! ([`run_sweep`]) that asks the server for every mission's manifest.
//!
//! **Credentials come only from [`EMAIL_ENV`] / [`PASSWORD_ENV`] /
//! [`CHARACTER_ENV`], read once at the start, wrapped at once in Eden's
//! redacted types** (`LoginName`, `Password`, `CharacterName`: their `Debug`
//! and `Display` print no value), and handed to the flow. Nothing here formats
//! one; the sweep writes only the map-files table, which holds ids. The sweep
//! also opens no reconnect record and no journal file (`ui_flow::live`), and
//! saves no preference blob (it ignores those updates).

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use eden_client::map_content::files::{
    CACHE_FILE, JoinMessage, MapFiles, Recorder, Sweep, SweepCommand, SweepEnd,
};
use eden_link::game::{GameLink, MapJoinEvent};

/// The run's switch: `1` with `EDEN_FLOW=live` runs [`run_sweep`].
pub(crate) const SWEEP_ENV: &str = "EDEN_MAP_FILES_SWEEP";
/// The account's login name.
pub(crate) const EMAIL_ENV: &str = "EDEN_SWEEP_EMAIL";
/// The account's password.
pub(crate) const PASSWORD_ENV: &str = "EDEN_SWEEP_PASSWORD";
/// The character to enter the game with.
pub(crate) const CHARACTER_ENV: &str = "EDEN_SWEEP_CHARACTER";

/// How long the sweep may take, login to logout.
const SWEEP_DEADLINE: Duration = Duration::from_hours(1);
/// How long each pregame step may take.
const STEP_DEADLINE: Duration = Duration::from_secs(120);

/// What the driver and the link share.
#[derive(Debug, Default)]
struct SweepShared {
    /// The sweep was asked for: the link runs it once in the world.
    requested: bool,
    /// Why it ended.
    end: Option<SweepEnd>,
    /// Requests sent.
    sent: usize,
    /// Pairs recorded this run.
    recorded: usize,
}

static SHARED: OnceLock<Arc<Mutex<SweepShared>>> = OnceLock::new();

fn shared() -> &'static Arc<Mutex<SweepShared>> {
    SHARED.get_or_init(Arc::default)
}

/// Whether this run is the sweep (switch set).
pub(crate) fn sweep_requested() -> bool {
    std::env::var_os(SWEEP_ENV).is_some_and(|v| v == "1")
}

/// The cache files under the profile, `None` without a profile.
fn cache_path(name: &str) -> Option<PathBuf> {
    crate::launcher::profile::data_file(eden_client::setup::import::CACHE_DIR)
        .map(|dir| dir.join(name))
}

/// The map containers the archive's map sweep found
/// (`explorer::sweep`'s cache): each row's first two numbers.
pub(crate) fn map_containers(text: &str) -> BTreeSet<u32> {
    text.lines()
        .filter(|l| !l.starts_with('#'))
        .flat_map(|l| {
            l.split('\t')
                .take(2)
                .map_while(|f| f.trim().parse::<u32>().ok())
        })
        .collect()
}

/// A link's join events, as the recorder takes them.
pub(crate) fn join_message(event: MapJoinEvent) -> Option<JoinMessage> {
    Some(match event {
        MapJoinEvent::MapData { map_id } => JoinMessage::MapData { map_id },
        MapJoinEvent::LoadMap { map_file_id } => JoinMessage::LoadMap { map_file_id },
        MapJoinEvent::Reconnect {
            map_id,
            map_file_id,
        } => JoinMessage::Reconnect {
            map_id,
            map_file_id,
        },
        MapJoinEvent::Manifest {
            kind,
            mission,
            files,
            ..
        } => JoinMessage::Manifest {
            kind,
            mission,
            files,
        },
        MapJoinEvent::PrefetchBatch(entries) => JoinMessage::PrefetchBatch(entries),
        _ => return None,
    })
}

/// The live game transport's recorder, and the sweep when asked for.
#[derive(Debug)]
pub(crate) struct MapFilesTap {
    recorder: Recorder,
    table: MapFiles,
    path: Option<PathBuf>,
    containers: BTreeSet<u32>,
    build: u32,
    sweep: Option<Sweep>,
}

impl MapFilesTap {
    /// The profile's table and map containers.
    pub(crate) fn from_profile() -> Self {
        let path = cache_path(CACHE_FILE);
        let table = path
            .as_deref()
            .map_or_else(MapFiles::default, MapFiles::load);
        // The archive's list, and the container's for a profile without one.
        let containers = [
            crate::explorer::sweep::CACHE_FILE,
            crate::explorer::sweep::CONTAINER_CACHE_FILE,
        ]
        .into_iter()
        .filter_map(|file| cache_path(file).and_then(|p| std::fs::read_to_string(p).ok()))
        .flat_map(|t| map_containers(&t))
        .collect();
        Self::new(table, path, containers)
    }

    /// A tap over `table`, saving to `path`.
    pub(crate) fn new(table: MapFiles, path: Option<PathBuf>, containers: BTreeSet<u32>) -> Self {
        Self {
            recorder: Recorder::new(),
            table,
            path,
            containers,
            build: 0,
            sweep: None,
        }
    }

    /// A new link under `build`.
    pub(crate) fn link_changed(&mut self, build: u32) {
        self.recorder.link_changed();
        self.build = build;
    }

    /// The link failed or closed: a running sweep ends.
    pub(crate) fn link_failed(&mut self) {
        if let Some(sweep) = self.sweep.as_mut() {
            sweep.fail();
            publish(sweep);
        }
    }

    /// Takes `link`'s join events, records them, and steps the sweep.
    pub(crate) fn drain(&mut self, link: &GameLink, in_world: bool, now: Instant) {
        let messages: Vec<JoinMessage> = link
            .take_map_join_events()
            .into_iter()
            .filter_map(join_message)
            .collect();
        self.record(&messages, now);
        if in_world && self.sweep.is_none() && shared().lock().is_ok_and(|s| s.requested) {
            // Missions already recorded go in the 146 mask, so a later run asks only for the rest.
            self.sweep = Some(Sweep::with_known(self.table.rows().map(|row| row.map_id)));
        }
        let Some(sweep) = self.sweep.as_mut() else {
            return;
        };
        if let Some(command) = sweep.poll(now) {
            let sent = match command {
                SweepCommand::RequestBatch(mask) => link.request_prefetch_batch(&mask),
                SweepCommand::RequestManifest(mission) => link.request_prefetch_manifest(mission),
            };
            if sent.is_err() {
                sweep.fail();
            }
        }
        publish(sweep);
    }

    /// Records `messages` (and feeds them to a running sweep).
    pub(crate) fn record(&mut self, messages: &[JoinMessage], now: Instant) {
        let containers = &self.containers;
        let is_map = |f: u32| containers.contains(&f);
        let mut changed = 0_usize;
        for message in messages {
            if let Some(pair) = self.recorder.observe(message, self.build, &is_map)
                && self.table.insert(pair)
            {
                changed = changed.saturating_add(1);
            }
            if let Some(sweep) = self.sweep.as_mut() {
                sweep.observe(message, now);
            }
        }
        if changed == 0 {
            return;
        }
        if let Ok(mut s) = shared().lock() {
            s.recorded = s.recorded.saturating_add(changed);
        }
        if let Some(path) = self.path.as_deref()
            && let Err(error) = self.table.save(path)
        {
            tracing::warn!(kind = ?error.kind(), "map files: the cache was not written");
        }
    }
}

/// The sweep's progress, for the driver.
fn publish(sweep: &Sweep) {
    if let Ok(mut s) = shared().lock() {
        s.end = sweep.end();
        s.sent = sweep.sent();
    }
}

/// The three credentials, read once and wrapped at once.
struct SweepLogin {
    email: eden_client::session::flow::LoginName,
    password: eden_core::Password,
    character: eden_client::CharacterName,
}

/// Reads the three variables. `Err` names the missing variable, never a value.
fn sweep_login(var: impl Fn(&str) -> Option<String>) -> Result<SweepLogin, &'static str> {
    let email = var(EMAIL_ENV).filter(|v| !v.is_empty()).ok_or(EMAIL_ENV)?;
    let password = var(PASSWORD_ENV)
        .filter(|v| !v.is_empty())
        .ok_or(PASSWORD_ENV)?;
    let character = var(CHARACTER_ENV)
        .filter(|v| !v.is_empty())
        .ok_or(CHARACTER_ENV)?;
    Ok(SweepLogin {
        email: eden_client::session::flow::LoginName::new(email),
        password: eden_core::Password::new(password),
        character: eden_client::CharacterName::new(character),
    })
}

/// `EDEN_FLOW=live EDEN_MAP_FILES_SWEEP=1`: logs in, enters the game with
/// [`CHARACTER_ENV`]'s character, runs the sweep on the game link until it
/// ends, logs out, exits. Exit 0 when the sweep completed.
pub(crate) fn run_sweep() -> std::process::ExitCode {
    let login = match sweep_login(|k| std::env::var(k).ok()) {
        Ok(login) => login,
        Err(missing) => {
            crate::report(&format_args!("map-files sweep: {missing} is not set"));
            return std::process::ExitCode::from(crate::EXIT_FAILED);
        }
    };
    if let Ok(mut s) = shared().lock() {
        s.requested = true;
    }
    let host = match crate::ui_flow::live::live_host() {
        Ok(host) => host,
        Err(error) => {
            crate::report(&format_args!("map-files sweep: no live session: {error}"));
            return std::process::ExitCode::from(crate::EXIT_FAILED);
        }
    };
    let end = drive(&host, login);
    let s = shared().lock().map_or((0, 0), |s| (s.sent, s.recorded));
    crate::report(&format_args!(
        "map-files sweep: {end}; {} requests sent, {} pairs recorded",
        s.0, s.1
    ));
    let complete = end == "complete";
    // The host's drop is Log Out's goodbye: `CtoS 8`, `CtoA 14`, `13`.
    drop(host);
    if complete {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::from(crate::EXIT_FAILED)
    }
}

/// The pregame, then the wait for the sweep's end. Returns the end's word.
fn drive(host: &crate::ui_flow::FlowHost, login: SweepLogin) -> &'static str {
    use crate::ui_flow::FlowCommand;
    use eden_client::session::flow::{FlowStage, FlowUpdate};
    let SweepLogin {
        email,
        password,
        character,
    } = login;
    host.send(FlowCommand::SignIn(email, password));
    let started = Instant::now();
    let mut step = Instant::now();
    let mut played = false;
    let mut in_world = false;
    loop {
        for update in host.drain() {
            match update {
                FlowUpdate::Stage(FlowStage::Login { failure: Some(_) }) => return "login refused",
                FlowUpdate::Stage(
                    FlowStage::SecondFactor { .. } | FlowStage::ChooseAccount { .. },
                ) => {
                    return "the account needs a second factor or a choice";
                }
                FlowUpdate::Roster(roster) if !played => {
                    let slot = roster.characters().iter().position(|card| {
                        card.name.sorts_at_or_before(&character)
                            && character.sorts_at_or_before(&card.name)
                    });
                    let Some(slot) = slot else {
                        return "no character has that name";
                    };
                    host.send(FlowCommand::Play(slot));
                    played = true;
                    step = Instant::now();
                }
                FlowUpdate::PlayRefused { .. } => return "play refused",
                FlowUpdate::Stage(FlowStage::InWorld(_)) => {
                    in_world = true;
                }
                _ => {}
            }
        }
        if let Some(end) = shared().lock().ok().and_then(|s| s.end) {
            return match end {
                SweepEnd::Complete => "complete",
                SweepEnd::Timeout => "timeout",
                SweepEnd::Error => "link error",
                SweepEnd::Limit => "request limit",
            };
        }
        if !in_world && step.elapsed() > STEP_DEADLINE {
            return "the pregame did not reach the world";
        }
        if started.elapsed() > SWEEP_DEADLINE {
            return "deadline";
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(test)]
mod tests;
