//! The map explorer's background sweep: the map list of the archive the
//! explorer was given, or of Eden's container when there is none, cached
//! per archive.
//!
//! [`super::catalog`]'s module docs carry the design ("The list is read from
//! the archive at run time"); this is the mechanism.
//!
//! # The thread
//!
//! **One short-lived `std::thread`, `map-sweep`, per explorer**, spawned by
//! [`SweepWorker::start`] and ending on its own: it opens the archive and
//! reads the cache or, when the cache does not hold this archive, sweeps. The work is CPU-bound decompression, so a thread and
//! not a task; no runtime is involved.
//! **The seam is one `std::sync::mpsc` channel of owned [`SweepEvent`]s** —
//! the frame only `try_recv`s — **and one `Arc<AtomicBool>`** that
//! [`SweepWorker`]'s `Drop` sets, which the sweep checks before every record.
//! No `Mutex`, no `Arc<Mutex<_>>`. Not joined on drop: a cancelled sweep stops
//! at its next record, and the process does not wait two minutes to close a
//! window. There is no latest-wins queue because there is only ever one
//! request, made at start.
//!
//! # The cache
//!
//! `<profile>/cache/map-sweep.tsv` (a derived, discardable cache),
//! resolved through `launcher::profile`. Its key is the archive's
//! [`ArchiveIdentity`] — size, used MFT slots, modification time — written as
//! its second line; a file whose key differs, or that will not parse, is
//! ignored and rewritten after a fresh sweep. Written atomically
//! (`setup::settings::write_atomic`: a synced temp file renamed over it), so a
//! crash mid-write leaves the old cache or none, never half of one.
//!
//! The cache parser's minimum valid input is the two header lines and one row; it
//! reads at most [`MAX_CACHE_BYTES`] and allocates one [`ArchiveMap`] per row of
//! that; a truncated, foreign or malformed file is a miss (`None`), never an error
//! and never a panic.
//!
//! Eden-original; no reference-project provenance.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use eden_client::map_content::sweep::{ArchiveIdentity, SweepArchive, SweptMap};

use super::catalog::ArchiveMap;

/// The cache file's name in `<profile>/cache/`.
pub(crate) const CACHE_FILE: &str = "map-sweep.tsv";

/// The container's list's cache file, beside [`CACHE_FILE`]: its own file,
/// so a run without the archive never discards the archive's list.
pub(crate) const CONTAINER_CACHE_FILE: &str = "map-sweep-container.tsv";

/// The cache's first line, which also versions its shape.
const CACHE_MAGIC: &str = "# Eden map sweep cache, v1. Discardable: Eden rebuilds it.";

/// The most of a cache file read. 370 rows are about 11 KiB; a file larger
/// than this is not one Eden wrote.
const MAX_CACHE_BYTES: u64 = 1 << 20;

/// What the worker reports: one `Swept` or one `Failed`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum SweepEvent {
    /// The archive's own map list, from the cache (`cached`) or a sweep.
    Swept {
        /// Every map in the archive, ascending by file id. Never empty.
        maps: Vec<ArchiveMap>,
        /// Read from the cache rather than swept.
        cached: bool,
    },
    /// Why there is no list: the archive will not open, the sweep was
    /// cancelled, or it found no maps.
    Failed(String),
    /// After [`Self::Swept`]: the map names the profile's map-files table
    /// resolves to, by server file id (`super::names`).
    Names(Vec<super::names::MapName>),
}

/// What [`SweepWorker::poll`] found.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Polled {
    /// The next event.
    Event(SweepEvent),
    /// Nothing yet.
    Pending,
    /// The worker is gone: finished, or panicked before finishing.
    Ended,
}

/// What a sweep reads.
#[derive(Debug)]
pub(crate) enum SweepFrom {
    /// A retail archive.
    GameDat(PathBuf),
    /// Eden's container at this root (`None`: the process's container), for a
    /// profile with no archive.
    Container(Option<PathBuf>),
}

/// The running sweep, as the list panel holds it.
#[derive(Debug)]
pub(crate) struct SweepWorker {
    events: Receiver<SweepEvent>,
    cancel: Arc<AtomicBool>,
}

impl SweepWorker {
    /// Starts the worker over `from`, caching in `cache` when there is one.
    ///
    /// A container's cache is keyed by its live record count and index
    /// generation (no modification time), and kept in
    /// [`CONTAINER_CACHE_FILE`].
    ///
    /// # Errors
    ///
    /// The thread would not start.
    pub(crate) fn start(from: SweepFrom, cache: Option<PathBuf>) -> std::io::Result<Self> {
        let (tx, events) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&cancel);
        std::thread::Builder::new()
            .name("map-sweep".to_owned())
            .spawn(move || {
                eden_render::profile::thread_name("map-sweep");
                // A failed send means the explorer closed; nobody wants it.
                let mut send = |event: SweepEvent| {
                    let _ = tx.send(event);
                };
                let (opened, game_dat) = match from {
                    SweepFrom::GameDat(path) => (
                        SweepArchive::open(&path).map_err(|error| error.to_string()),
                        Some(path),
                    ),
                    SweepFrom::Container(root) => (
                        SweepArchive::open_container(root.as_deref()).map_or_else(
                            |error| Err(error.to_string()),
                            |c| c.ok_or_else(|| "there is no container".to_owned()),
                        ),
                        None,
                    ),
                };
                let archive = match opened {
                    Ok(archive) => archive,
                    Err(why) => {
                        send(SweepEvent::Failed(why));
                        return;
                    }
                };
                resolve(
                    archive.identity(),
                    cache.as_deref(),
                    || archive.sweep(&|| stop.load(Ordering::Relaxed)),
                    &mut send,
                );
                // The names need the client's string tables, which only an
                // archive gives here: the container's list keeps them as
                // they were.
                let Some(game_dat) = game_dat else {
                    send(SweepEvent::Names(Vec::new()));
                    return;
                };
                // The names: the map-files table beside the sweep cache.
                let table = cache
                    .as_deref()
                    .map(|c| c.with_file_name(eden_client::map_content::files::CACHE_FILE))
                    .map_or_else(eden_client::map_content::files::MapFiles::default, |p| {
                        eden_client::map_content::files::MapFiles::load(&p)
                    })
                    .with_fallback(&eden_client::map_content::files::MapFiles::kryta());
                send(SweepEvent::Names(super::names::resolve_from(
                    &game_dat, &table,
                )));
            })?;
        Ok(Self { events, cancel })
    }

    /// A worker whose events are `events`, for the panel's tests.
    #[cfg(test)]
    pub(crate) fn from_events(events: Receiver<SweepEvent>) -> Self {
        Self {
            events,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    /// The next event, without waiting.
    pub(crate) fn poll(&self) -> Polled {
        match self.events.try_recv() {
            Ok(event) => Polled::Event(event),
            Err(TryRecvError::Empty) => Polled::Pending,
            Err(TryRecvError::Disconnected) => Polled::Ended,
        }
    }
}

impl Drop for SweepWorker {
    /// Stops the sweep at its next record.
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// The worker's body once the archive's identity is known: the cache, then
/// the sweep. `sweep` is called **only** when the cache does not hold this
/// archive.
pub(crate) fn resolve(
    identity: ArchiveIdentity,
    cache: Option<&Path>,
    sweep: impl FnOnce() -> Option<Vec<SweptMap>>,
    send: &mut dyn FnMut(SweepEvent),
) {
    if let Some(maps) = cache.and_then(|path| read_cache(path, identity)) {
        send(SweepEvent::Swept { maps, cached: true });
        return;
    }
    let Some(swept) = sweep() else {
        send(SweepEvent::Failed("the search was cancelled".to_owned()));
        return;
    };
    let maps: Vec<ArchiveMap> = swept
        .iter()
        .map(|m| ArchiveMap {
            file_id: m.file_id,
            alt_file_id: m.alt_file_id,
            cells_x: m.cells_x,
            cells_y: m.cells_y,
        })
        .collect();
    if maps.is_empty() {
        // Merging nothing would empty the list; a retail archive always
        // holds maps, so this is the wrong file.
        send(SweepEvent::Failed(
            "the archive holds no map containers".to_owned(),
        ));
        return;
    }
    if let Some(path) = cache
        && let Err(error) = eden_client::setup::settings::write_atomic(
            path,
            render_cache(identity, &maps).as_bytes(),
        )
    {
        crate::report(&format_args!(
            "map sweep: the cache was not written ({error}); the next run sweeps again"
        ));
    }
    send(SweepEvent::Swept {
        maps,
        cached: false,
    });
}

/// The cache's key line for `identity`.
fn key_line(identity: ArchiveIdentity) -> String {
    format!(
        "key\t{}\t{}\t{}",
        identity.len,
        identity.used_slots,
        identity
            .modified_secs
            .map_or_else(String::new, |secs| secs.to_string())
    )
}

/// The cache file's text.
pub(crate) fn render_cache(identity: ArchiveIdentity, maps: &[ArchiveMap]) -> String {
    use std::fmt::Write as _;
    let mut out = format!("{CACHE_MAGIC}\n{}\n", key_line(identity));
    for map in maps {
        let alt = map
            .alt_file_id
            .map_or_else(String::new, |id| id.to_string());
        let _ = writeln!(
            out,
            "{}\t{alt}\t{}\t{}",
            map.file_id, map.cells_x, map.cells_y
        );
    }
    out
}

/// The cached maps when `text` is a cache of `identity`; `None` for any other
/// key, any malformed line, or no rows.
pub(crate) fn parse_cache(text: &str, identity: ArchiveIdentity) -> Option<Vec<ArchiveMap>> {
    let mut lines = text.lines();
    if lines.next()? != CACHE_MAGIC || lines.next()? != key_line(identity) {
        return None;
    }
    let mut maps = Vec::new();
    for line in lines {
        let mut fields = line.split('\t');
        let file_id = fields.next()?.parse().ok()?;
        let alt = fields.next()?;
        let alt_file_id = if alt.is_empty() {
            None
        } else {
            Some(alt.parse().ok()?)
        };
        let cells_x = fields.next()?.parse().ok()?;
        let cells_y = fields.next()?.parse().ok()?;
        if fields.next().is_some() {
            return None;
        }
        maps.push(ArchiveMap {
            file_id,
            alt_file_id,
            cells_x,
            cells_y,
        });
    }
    (!maps.is_empty()).then_some(maps)
}

/// [`parse_cache`] of the file at `path`, read up to [`MAX_CACHE_BYTES`].
fn read_cache(path: &Path, identity: ArchiveIdentity) -> Option<Vec<ArchiveMap>> {
    let file = std::fs::File::open(path).ok()?;
    let mut text = String::new();
    file.take(MAX_CACHE_BYTES.saturating_add(1))
        .read_to_string(&mut text)
        .ok()?;
    if u64::try_from(text.len()).unwrap_or(u64::MAX) > MAX_CACHE_BYTES {
        return None;
    }
    parse_cache(&text, identity)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::arithmetic_side_effects)]

    use std::cell::Cell;

    use eden_client::map_content::sweep::{ArchiveIdentity, SweptMap};

    use super::{SweepEvent, parse_cache, render_cache, resolve};
    use crate::explorer::catalog::ArchiveMap;

    /// One archive's identity.
    const ARCHIVE: ArchiveIdentity = ArchiveIdentity {
        len: 4_398_395_392,
        used_slots: 178_617,
        modified_secs: Some(1_793_750_400),
    };

    fn swept() -> Vec<SweptMap> {
        vec![
            SweptMap {
                file_id: 14_936,
                alt_file_id: Some(380_720),
                cells_x: 576,
                cells_y: 448,
            },
            SweptMap {
                file_id: 389_519,
                alt_file_id: None,
                cells_x: 0,
                cells_y: 0,
            },
        ]
    }

    /// A fresh, empty folder under the test temp directory.
    fn temp(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("eden-map-sweep-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    /// Catches a cache keyed on fewer than the three identifiers, or a parser
    /// that accepts a half-written row or a foreign file.
    #[test]
    fn the_cache_reads_back_only_under_its_own_key() {
        let maps: Vec<ArchiveMap> = vec![
            ArchiveMap {
                file_id: 14_936,
                alt_file_id: Some(380_720),
                cells_x: 576,
                cells_y: 448,
            },
            ArchiveMap {
                file_id: 389_519,
                alt_file_id: None,
                cells_x: 0,
                cells_y: 0,
            },
        ];
        let text = render_cache(ARCHIVE, &maps);
        assert_eq!(parse_cache(&text, ARCHIVE), Some(maps.clone()));
        let other_slots = ArchiveIdentity {
            used_slots: ARCHIVE.used_slots + 1,
            ..ARCHIVE
        };
        assert_eq!(parse_cache(&text, other_slots), None, "another slot count");
        let other_date = ArchiveIdentity {
            modified_secs: Some(1),
            ..ARCHIVE
        };
        assert_eq!(parse_cache(&text, other_date), None, "another date");
        let other_len = ArchiveIdentity { len: 1, ..ARCHIVE };
        assert_eq!(parse_cache(&text, other_len), None, "another size");
        let half = text
            .trim_end()
            .trim_end_matches(|c: char| c.is_ascii_digit());
        assert_eq!(parse_cache(half, ARCHIVE), None, "a truncated row");
        assert_eq!(parse_cache("", ARCHIVE), None);
        assert_eq!(parse_cache("junk\nmore junk\n", ARCHIVE), None);
        let header_only = render_cache(ARCHIVE, &[]);
        assert_eq!(parse_cache(&header_only, ARCHIVE), None, "no rows");
    }

    /// Catches a worker that sweeps again when the cache holds this archive, or that serves a cache
    /// for a different archive. The sweep is a counter, so each case is a count of calls.
    #[test]
    fn a_matching_cache_is_read_and_a_new_archive_is_swept() {
        let dir = temp("resolve");
        let cache = dir.join(super::CACHE_FILE);
        let calls = Cell::new(0_u32);
        let sweep = || {
            calls.set(calls.get() + 1);
            Some(swept())
        };
        let run = |identity| {
            let mut events = Vec::new();
            resolve(identity, Some(&cache), sweep, &mut |e| {
                events.push(e);
            });
            events
        };

        // No cache: one sweep, written.
        let events = run(ARCHIVE);
        assert_eq!(calls.get(), 1);
        assert!(matches!(
            events.first(),
            Some(SweepEvent::Swept { cached: false, maps }) if maps.len() == 2
        ));
        assert!(cache.is_file(), "the sweep is cached");

        // The same archive again: the cache, no sweep.
        let events = run(ARCHIVE);
        assert_eq!(calls.get(), 1, "a matching cache must not sweep");
        assert!(matches!(
            events.first(),
            Some(SweepEvent::Swept { cached: true, maps }) if maps.len() == 2
        ));

        // A different archive of the same size: swept again.
        let grown = ArchiveIdentity {
            used_slots: ARCHIVE.used_slots + 3,
            ..ARCHIVE
        };
        run(grown);
        assert_eq!(calls.get(), 2, "another key must sweep");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Catches a cancelled or empty sweep reported as a list (an empty one
    /// would empty the list) or cached, so the next run serves the failure.
    #[test]
    fn a_cancelled_or_empty_sweep_fails_and_caches_nothing() {
        let dir = temp("fail");
        let cache = dir.join(super::CACHE_FILE);
        for answer in [None, Some(Vec::new())] {
            let mut events = Vec::new();
            resolve(ARCHIVE, Some(&cache), || answer, &mut |e| events.push(e));
            assert!(
                matches!(events.as_slice(), [SweepEvent::Failed(_)]),
                "{events:?}"
            );
            assert!(!cache.exists(), "a failure is not cached");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every event the worker sends, until it ends.
    fn drain(worker: &super::SweepWorker) -> Vec<SweepEvent> {
        let mut events = Vec::new();
        let started = std::time::Instant::now();
        while started.elapsed() < std::time::Duration::from_secs(30) {
            match worker.poll() {
                super::Polled::Event(event) => events.push(event),
                super::Polled::Pending => std::thread::sleep(std::time::Duration::from_millis(5)),
                super::Polled::Ended => break,
            }
        }
        events
    }

    /// **A profile with no archive lists the container's maps, cached**: the
    /// worker over a container holding two maps (one under two ids) and a
    /// non-map sends the two rows swept, then an empty name list (the names
    /// stay as they were); a second worker reads the same rows from the
    /// cache; a root with no container fails without a cache file.
    ///
    /// **Fails if** the worker sweeps a container only with an archive
    /// (no `Swept`), the container's list is not cached (`cached: false` the
    /// second time), or the worker ends without its last event.
    #[test]
    fn with_no_game_dat_the_worker_lists_the_containers_maps_cached() {
        use eden_container::{Container, ContainerOptions};
        use eden_core::AssetId;
        let dir = temp("container");
        let root = dir.join("eden.container");
        std::fs::create_dir_all(&root).expect("root");
        Container::create(&root, ContainerOptions::default()).expect("create");
        let container = Container::open(&root).expect("open");
        let mut writer = container.open_writer().expect("writer");
        let map_a = b"ffna\x03 map A".as_slice();
        for (id, bytes) in [
            (14_936_u64, map_a),
            (380_720, map_a),
            (389_519, b"ffna\x03 map B".as_slice()),
            (7, b"ffna\x02 not a map".as_slice()),
        ] {
            writer
                .put_and_commit(AssetId::from_raw(id), bytes)
                .expect("put");
        }
        drop(writer);
        drop(container);
        let cache = dir.join(super::CONTAINER_CACHE_FILE);
        let start = |root: &std::path::Path| {
            super::SweepWorker::start(
                super::SweepFrom::Container(Some(root.to_path_buf())),
                Some(cache.clone()),
            )
            .expect("the thread starts")
        };
        let rows = |cached| {
            vec![
                SweepEvent::Swept {
                    maps: vec![
                        ArchiveMap {
                            file_id: 14_936,
                            alt_file_id: Some(380_720),
                            cells_x: 0,
                            cells_y: 0,
                        },
                        ArchiveMap {
                            file_id: 389_519,
                            alt_file_id: None,
                            cells_x: 0,
                            cells_y: 0,
                        },
                    ],
                    cached,
                },
                SweepEvent::Names(Vec::new()),
            ]
        };
        assert_eq!(drain(&start(&root)), rows(false), "swept");
        assert!(cache.is_file(), "the container's list is cached");
        assert_eq!(drain(&start(&root)), rows(true), "from the cache");

        let _ = std::fs::remove_file(&cache);
        let events = drain(&start(&dir.join("absent")));
        assert!(
            matches!(events.first(), Some(SweepEvent::Failed(_))),
            "{events:?}"
        );
        assert!(!cache.exists(), "a failure is not cached");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
