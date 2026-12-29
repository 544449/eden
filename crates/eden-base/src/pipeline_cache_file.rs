//! `EDEN_PIPELINE_CACHE=<file>`: where the renderer keeps its pipeline cache
//! between runs (`eden_render::pipeline_cache`).
//!
//! Unset, `1` or `on`: `pipeline-cache.bin` in Eden's profile
//! (`crate::profile`: a portable one keeps it in its
//! folder). `0`, `off` or
//! `false` (any case): no file. The file is read when a device is created and written
//! at a frame-report tick once builds have settled (on a worker, only after a
//! build, and at most every [`GAP`] unless many were asked for, as a map's load
//! does: a save writes the whole file), as the
//! window closes or the phone's app goes away, and after a shot that was given
//! a cache ([`shot_saves`]).
//!
//! **On by default** since vulkano's vertex attributes reach the driver in a
//! fixed order (the vendored `vendor/vulkano-0.35.2`): measured on map
//! 214476, run 1 built the pipelines in
//! 30,144 ms and wrote 3,746,856 bytes; run 2 loaded them, built the same
//! 138 in 148 ms, the file did not grow and the shot was byte-identical.
//! Before the sort, run 2 rebuilt everything and the file grew.
//!
//! Eden-original; no reference-project provenance.

use std::sync::{Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

use eden_client::setup::profile::{Profile, ProfileOrigin};
use eden_render::pipeline_cache::{self, Pending, SaveCost, Saved};

/// The variable.
const PIPELINE_CACHE_ENV: &str = "EDEN_PIPELINE_CACHE";
/// The file's name in the local data directory.
const FILE_NAME: &str = "pipeline-cache.bin";

/// Whether an unset variable means the local data directory's file.
const DEFAULT_ON: bool = true;

/// The least time between two saves while Eden runs. OURS: saving at every 10 s
/// tick with a new pipeline wrote gigabytes. A crash loses at most this long's
/// pipelines, which are then built again.
const GAP: Duration = Duration::from_secs(300);

/// From this many pipelines asked for since the last save the next tick saves.
/// OURS: of eleven loads seen, the largest built 60 to 88 in their
/// pipeline step, the others 0 to 47.
const MANY: u32 = 50;

/// The longest the closing window waits for its save (one of 90 MB: 0.4 s).
const EXIT_WAIT: Duration = Duration::from_secs(2);

/// When the latest save in the background started.
static LAST: Mutex<Option<Instant>> = Mutex::new(None);

/// Whether a tick saves: `since` the last save (`None`: none yet), `asked`
/// pipelines asked for since it. Not while builds go on: a map's come in after
/// its load, and those not yet built would wait for the next save.
fn due(pending: Pending, since: Option<Duration>, asked: u32) -> bool {
    let waited = since.is_none_or(|since| since >= GAP);
    pending == Pending::Due && (waited || asked >= MANY)
}

/// Names the file before any device exists.
pub fn install() {
    pipeline_cache::set_file(file());
}

/// Map `file_id`'s pipeline key log beside the
/// cache file (`pipeline-keys-<file_id>.bin`); `None` while the cache is off.
fn key_log_file(file_id: u32) -> Option<std::path::PathBuf> {
    let cache = file()?;
    Some(cache.with_file_name(format!("pipeline-keys-{file_id}.bin")))
}

/// Map `file_id`'s key log from an earlier load (`Scene::pipeline_log`), if
/// any.
pub fn read_key_log(file_id: u32) -> Option<Vec<u8>> {
    std::fs::read(key_log_file(file_id)?).ok()
}

/// Writes map `file_id`'s key log; a failure is reported and changes
/// nothing (the next load builds as before).
pub fn save_key_log(file_id: u32, log: &[u8]) {
    let Some(path) = key_log_file(file_id) else {
        return;
    };
    if log.is_empty() {
        return;
    }
    // Its folder may not be there yet: the cache itself is written later.
    let folder = path.parent().map_or(Ok(()), std::fs::create_dir_all);
    if let Err(error) = folder.and_then(|()| std::fs::write(&path, log)) {
        tracing::warn!("map {file_id}: pipeline key log not saved: {error}");
    }
}

/// The file [`install`] names: the variable's choice, the profile's
/// [`FILE_NAME`] by default.
pub fn file() -> Option<std::path::PathBuf> {
    let value = std::env::var(PIPELINE_CACHE_ENV).ok();
    match choice(value.as_deref()) {
        Choice::Off => None,
        Choice::Default => crate::profile::data_file(FILE_NAME),
        Choice::Path(path) => Some(path),
    }
}

/// What the variable asks for.
#[derive(Debug, PartialEq, Eq)]
enum Choice {
    Off,
    Default,
    Path(std::path::PathBuf),
}

/// The variable's value read: `0`/`off`/`false` (any case) is off, unset,
/// empty, `1`/`on`/`true` the local data file, anything else a path.
fn choice(value: Option<&str>) -> Choice {
    let value = value.map_or_default(str::trim);
    let is = |words: [&str; 2]| words.iter().any(|w| value.eq_ignore_ascii_case(w));
    if value == "0" || is(["off", "false"]) || (value.is_empty() && !DEFAULT_ON) {
        Choice::Off
    } else if value.is_empty() || value == "1" || is(["on", "true"]) {
        Choice::Default
    } else {
        Choice::Path(std::path::PathBuf::from(value))
    }
}

/// Whether a headless shot writes the cache and the map's key log: only where
/// `--profile` or the variable's path says to. One that names neither reads the
/// player's own and leaves it as it is, or tools fill it with programs the
/// player's Eden never asks for.
pub fn shot_saves() -> bool {
    let value = std::env::var(PIPELINE_CACHE_ENV).ok();
    let origin = crate::profile::get().map(Profile::origin);
    given(&choice(value.as_deref()), origin)
}

/// [`shot_saves`] for the variable's `choice` and a profile of this `origin`.
fn given(choice: &Choice, origin: Option<ProfileOrigin>) -> bool {
    match choice {
        Choice::Off => false,
        Choice::Path(_) => true,
        Choice::Default => origin == Some(ProfileOrigin::Flag),
    }
}

/// Logs what the latest device's load of the file did, once.
pub fn report_opened() {
    if let Some(line) = pipeline_cache::take_opened() {
        crate::report(&format_args!("pipeline cache: {line}"));
    }
}

/// Writes a shot's cache when it changed and `saves` ([`shot_saves`]), on this
/// thread: the process ends next.
pub fn save_shot(saves: bool) {
    report_opened();
    if saves {
        let (outcome, cost) = pipeline_cache::save_timed();
        log("shot", &outcome, cost, false);
    } else if file().is_some() {
        crate::report(&format_args!(
            "pipeline cache: a shot writes it only with --profile or {PIPELINE_CACHE_ENV}=<file>"
        ));
    }
}

/// Writes the cache when it changed, on a worker (a 46 MB
/// cache's `get_data` alone held the window 93-160 ms every frame tick), when
/// it is [`due`]. Asked at every frame-report tick.
pub fn save_in_background() {
    report_opened();
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    let since = last.map(|last| last.elapsed());
    let asked = pipeline_cache::asked_since_save();
    if !due(pipeline_cache::pending(), since, asked) {
        return;
    }
    // `false`: the previous worker still runs; the next tick asks again.
    if pipeline_cache::spawn_save(|saved, cost| log("frame tick", &saved, cost, true)) {
        *last = Some(Instant::now());
    }
}

/// The phone's app goes away and may not come back: what waits is saved, on a
/// worker.
pub fn save_as_it_leaves() {
    if pipeline_cache::pending() != Pending::Clean {
        let _started =
            pipeline_cache::spawn_save(|saved, cost| log("app left", &saved, cost, true));
    }
}

/// The window closes: what waits is saved, on a worker that is waited for no
/// longer than [`EXIT_WAIT`]. One cut off leaves the file as it was (a rename
/// ends a save). Call it while the device lives.
pub fn save_at_exit() {
    let began = Instant::now();
    let left = || EXIT_WAIT.saturating_sub(began.elapsed());
    let (done, ended) = mpsc::channel();
    // A save still running has what waited until it ended: then none is left.
    while pipeline_cache::pending() != Pending::Clean && !left().is_zero() {
        let done = done.clone();
        if pipeline_cache::spawn_save(move |saved, cost| {
            log("exit", &saved, cost, true);
            let _ = done.send(());
        }) {
            if ended.recv_timeout(left()).is_err() {
                crate::report(&format_args!(
                    "pipeline cache: the save at exit took too long; not waited for"
                ));
            }
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The save's log line; an unchanged read only from a worker.
fn log(when: &str, saved: &Result<Saved, String>, cost: SaveCost, worker: bool) {
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
    let spent = format!(
        "read {:.1} ms, frame + XXH3 {:.1} ms, write {:.1} ms{}",
        ms(cost.read),
        ms(cost.frame),
        ms(cost.write),
        if worker { ", on a worker" } else { "" }
    );
    match saved {
        Ok(Saved::Wrote(bytes)) => {
            crate::report(&format_args!(
                "pipeline cache: {bytes} bytes written ({when}; {spent})"
            ));
        }
        Ok(Saved::Unchanged) if worker && !cost.read.is_zero() => {
            crate::report(&format_args!("pipeline cache: unchanged ({when}; {spent})"));
        }
        // A too-large cache: `eden_render::pipeline_cache` warns once per run,
        // with both sizes; the file there is kept.
        Ok(Saved::TooLarge(_) | Saved::Nothing | Saved::Unchanged) => {}
        Err(error) => crate::report(&format_args!(
            "pipeline cache: not written ({when}): {error}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::{Choice, Duration, GAP, MANY, Pending, ProfileOrigin, choice, due, given};

    /// **The whole file is written seldom**: a tick waits [`GAP`] since the
    /// last save unless many were asked for, never saves while builds go on
    /// (they would not be in it), and nothing new is never saved.
    ///
    /// Fails when a few pipelines are saved without the gap, or a save runs
    /// while building.
    #[test]
    fn a_save_waits_for_the_gap_unless_a_map_asked_for_many() {
        let soon = Some(GAP.saturating_sub(Duration::from_secs(1)));
        assert!(due(Pending::Due, None, 1), "the first");
        assert!(due(Pending::Due, Some(GAP), 1));
        assert!(due(Pending::Due, soon, MANY), "a map's load");
        assert!(!due(Pending::Due, soon, MANY - 1));
        assert!(!due(Pending::Clean, None, MANY));
        assert!(!due(Pending::Building, Some(GAP), MANY));
        assert!(!due(Pending::Building, None, MANY));
    }

    /// Off, the default file, or a path; a word in any case is not a file
    /// name in the working directory (`Off` once wrote one).
    #[test]
    fn the_variable_reads_as_off_default_or_a_path() {
        for off in ["0", "off", "OFF", "Off", "false", " FALSE "] {
            assert_eq!(choice(Some(off)), Choice::Off, "{off}");
        }
        for on in [
            None,
            Some(""),
            Some("1"),
            Some("on"),
            Some("On"),
            Some("true"),
        ] {
            assert_eq!(choice(on), Choice::Default, "{on:?}");
        }
        assert_eq!(
            choice(Some("C:/cache/pc.bin")),
            Choice::Path("C:/cache/pc.bin".into())
        );
    }

    /// **A shot writes no cache it was not given**: the player's own is only
    /// read.
    ///
    /// Fails when any profile counts as given.
    #[test]
    fn a_shot_writes_only_the_cache_it_was_given() {
        let players = [
            None,
            Some(ProfileOrigin::PlatformDefault),
            Some(ProfileOrigin::PortableMarker),
        ];
        let flag = Some(ProfileOrigin::Flag);
        for origin in players {
            for value in [None, Some("1"), Some("off")] {
                assert!(!given(&choice(value), origin), "{value:?} {origin:?}");
            }
            assert!(given(&choice(Some("C:/cache/pc.bin")), origin));
        }
        assert!(given(&choice(None), flag) && given(&choice(Some("1")), flag));
        assert!(!given(&choice(Some("off")), flag), "there is no file");
    }
}
