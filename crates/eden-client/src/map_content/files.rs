//! The map id <-> map file join, recorded from the wire,
//! and the sweep that asks the server
//! for every mission's manifest.
//!
//! The client has no static table from mission id to archive map file: it
//! learns the file from the server. [`Recorder`] pairs what a game link reports
//! ([`JoinMessage`], converted from `eden_link`'s `MapJoinEvent` by the
//! composition root):
//!
//! - `409 MapData`'s map id with the **next** `405 LoadMap`'s file id on the
//!   same link (a `405` with no `409` before it pairs with nothing);
//! - `420 Reconnect`'s two fields directly;
//! - a type-0 or type-3 manifest's mission id with the **one** map container in
//!   its phase-1 file list (none, or more than one, pairs nothing).
//!
//! [`MapFiles`] is the merged table, kept at `<profile>/cache/`[`CACHE_FILE`]:
//! `map id, file id, source, build`, one row per map id, the newest
//! observation winning. It is client data learned at run time and is never
//! checked in.
//!
//! [`Sweep`] drives the prefetch exchange the client runs in the background:
//! `CtoS 146` with the marked-mission mask, a `415` batch of `(mission,
//! version)`, then one `CtoS 147` per listed mission, each sent after the
//! previous answer and at least [`PACE`] apart, its type-3 manifest marking the
//! mission (bit `mission` of the mask). It stops at the first error, timeout
//! or empty batch.
//!
//! Eden-original; the message semantics are the client's, as cited.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;
use std::path::Path;
use std::time::{Duration, Instant};

/// The cache file's name under `<profile>/cache/`.
pub const CACHE_FILE: &str = "map-files.tsv";

/// Kryta's `(map id, map file id)` pairs, the explorer's fallback where the
/// cache has no pair: `github.com/apoguita/Kryta` at commit
/// `41da0983de7a5a1dc5e264b6948a58a50058b207`, `map_id` and `map_file_id`
/// only, without Kryta's own maps (ids from 10000). AGPL-3.0-or-later, as
/// Eden.
pub const KRYTA_TABLE: &str = include_str!("files/kryta.tsv");

/// The client's `CtoS 146` mask bound.
pub const MASK_BYTES: usize = 116;

/// The least time between two sweep requests (the client's own cadence is about
/// 120 ms per manifest).
pub const PACE: Duration = Duration::from_millis(120);

/// How long the sweep waits for a batch answer before it stops.
pub const ANSWER_TIMEOUT: Duration = Duration::from_secs(20);

/// How long the sweep waits for one manifest before it skips that mission
/// (a mission may never answer).
pub const MANIFEST_TIMEOUT: Duration = Duration::from_secs(5);

/// Unanswered manifests in a row that end the sweep as [`SweepEnd::Timeout`].
pub const MAX_SKIPS_IN_ROW: usize = 3;

/// The most manifests one sweep requests (the batch lists 715 missions).
pub const MAX_REQUESTS: usize = 1024;

/// One message of the join, as a game link reported it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JoinMessage {
    /// `409 MapData`.
    MapData {
        /// The mission id.
        map_id: u16,
    },
    /// `405 LoadMap`.
    LoadMap {
        /// The archive file id.
        map_file_id: u32,
    },
    /// `420 Reconnect`.
    Reconnect {
        /// The mission id.
        map_id: u16,
        /// The file id.
        map_file_id: u32,
    },
    /// A completed manifest.
    Manifest {
        /// `407`'s type byte.
        kind: u8,
        /// `407`'s mission id.
        mission: u16,
        /// Phase 1's file ids.
        files: Vec<u32>,
    },
    /// `415 PrefetchBatch`: `(mission, version)` entries.
    PrefetchBatch(Vec<(u16, u32)>),
}

/// Where a pair came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// `409` then `405`.
    LoadMap,
    /// `420`.
    Reconnect,
    /// A manifest's one map container.
    Manifest,
    /// Kryta's table ([`KRYTA_TABLE`]): a fallback, assumed right until the
    /// wire confirms the pair. Never written to the cache file.
    Kryta,
}

impl Source {
    /// The cache file's word.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::LoadMap => "load",
            Self::Reconnect => "reconnect",
            Self::Manifest => "manifest",
            Self::Kryta => "kryta",
        }
    }

    fn from_word(word: &str) -> Option<Self> {
        match word {
            "load" => Some(Self::LoadMap),
            "reconnect" => Some(Self::Reconnect),
            "manifest" => Some(Self::Manifest),
            "kryta" => Some(Self::Kryta),
            _ => None,
        }
    }
}

/// One learned pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapFile {
    /// The mission id.
    pub map_id: u16,
    /// The archive map file id.
    pub file_id: u32,
    /// Where it came from.
    pub source: Source,
    /// The client build it was seen under.
    pub build: u32,
}

/// Pairs one game link's join messages ([`JoinMessage`]).
#[derive(Debug, Default)]
pub struct Recorder {
    /// The last `409`'s map id, waiting for its `405`.
    pending: Option<u16>,
}

impl Recorder {
    /// Nothing seen.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A new game link: a `409` from the last one pairs with nothing here.
    pub fn link_changed(&mut self) {
        self.pending = None;
    }

    /// One message; the pair it completes, if any. `is_map_file` says which
    /// file ids are map containers (the archive's map sweep).
    pub fn observe(
        &mut self,
        message: &JoinMessage,
        build: u32,
        is_map_file: &dyn Fn(u32) -> bool,
    ) -> Option<MapFile> {
        let pair = |map_id, file_id, source| MapFile {
            map_id,
            file_id,
            source,
            build,
        };
        match message {
            JoinMessage::MapData { map_id } => {
                self.pending = Some(*map_id);
                None
            }
            JoinMessage::LoadMap { map_file_id } => self
                .pending
                .take()
                .map(|map_id| pair(map_id, *map_file_id, Source::LoadMap)),
            JoinMessage::Reconnect {
                map_id,
                map_file_id,
            } => {
                self.pending = None;
                Some(pair(*map_id, *map_file_id, Source::Reconnect))
            }
            JoinMessage::Manifest {
                kind: 0 | 3,
                mission,
                files,
            } => {
                let mut maps = files.iter().copied().filter(|f| is_map_file(*f));
                match (maps.next(), maps.next()) {
                    (Some(file_id), None) => Some(pair(*mission, file_id, Source::Manifest)),
                    _ => None,
                }
            }
            JoinMessage::Manifest { .. } | JoinMessage::PrefetchBatch(_) => None,
        }
    }
}

/// The merged table: one file per map id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MapFiles {
    rows: BTreeMap<u16, MapFile>,
    malformed: usize,
}

impl MapFiles {
    /// Parses the cache file. **Total**: a line that is not a row is counted
    /// ([`Self::malformed`]) and skipped; `#` lines are comments.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let mut out = Self::default();
        for line in text.lines() {
            let line = line.trim_end_matches('\r');
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            match parse_row(line) {
                Some(row) => {
                    out.rows.insert(row.map_id, row);
                }
                None => out.malformed = out.malformed.saturating_add(1),
            }
        }
        out
    }

    /// Reads `path`; a missing or unreadable file is an empty table.
    #[must_use]
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path).map_or_else(|_| Self::default(), |t| Self::parse(&t))
    }

    /// [`KRYTA_TABLE`] as rows of [`Source::Kryta`] (build 0). Total, as
    /// [`Self::parse`]: a line that is not `map_id\tfile_id` with two
    /// non-zero ids is counted and skipped.
    #[must_use]
    pub fn parse_kryta(text: &str) -> Self {
        let mut out = Self::default();
        for line in text.lines() {
            let line = line.trim_end_matches('\r');
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            match parse_kryta_row(line) {
                Some(row) => {
                    out.rows.insert(row.map_id, row);
                }
                None => out.malformed = out.malformed.saturating_add(1),
            }
        }
        out
    }

    /// The checked-in Kryta fallback ([`KRYTA_TABLE`]).
    #[must_use]
    pub fn kryta() -> Self {
        Self::parse_kryta(KRYTA_TABLE)
    }

    /// The cache under `cache_dir` ([`CACHE_FILE`]; none or missing: empty),
    /// then [`Self::kryta`] for the maps it lacks: the table the explorer
    /// and `/litecensus` name a map's file by.
    #[must_use]
    pub fn cached_then_kryta(cache_dir: Option<&Path>) -> Self {
        cache_dir
            .map_or_else(Self::default, |dir| Self::load(&dir.join(CACHE_FILE)))
            .with_fallback(&Self::kryta())
    }

    /// This table, then `fallback`'s rows for map ids this one lacks: **a
    /// cache pair always wins**.
    #[must_use]
    pub fn with_fallback(&self, fallback: &Self) -> Self {
        let mut out = self.clone();
        for row in fallback.rows.values() {
            out.rows.entry(row.map_id).or_insert(*row);
        }
        out
    }

    /// The source of `map_id`'s pair.
    #[must_use]
    pub fn source_of(&self, map_id: u16) -> Option<Source> {
        self.rows.get(&map_id).map(|r| r.source)
    }

    /// Writes the table to `path`, atomically. [`Source::Kryta`] rows are
    /// left out: the cache holds only what the wire said.
    ///
    /// # Errors
    ///
    /// The file system's.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        crate::setup::settings::write_atomic(path, self.to_text().as_bytes())
    }

    /// The file's text.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut out = String::from(
            "# Eden map files, learned from the game server.\n\
             # map_id\tfile_id\tsource\tbuild\n",
        );
        for row in self.rows.values().filter(|r| r.source != Source::Kryta) {
            // Writing to a `String` cannot fail.
            let _ = writeln!(
                out,
                "{}\t{}\t{}\t{}",
                row.map_id,
                row.file_id,
                row.source.word(),
                row.build
            );
        }
        out
    }

    /// Adds `row`; returns whether the table changed.
    pub fn insert(&mut self, row: MapFile) -> bool {
        self.rows.insert(row.map_id, row) != Some(row)
    }

    /// The file for `map_id`.
    #[must_use]
    pub fn file_of(&self, map_id: u16) -> Option<u32> {
        self.rows.get(&map_id).map(|r| r.file_id)
    }

    /// Every map id that loads `file_id`, ascending.
    #[must_use]
    pub fn maps_of(&self, file_id: u32) -> Vec<u16> {
        self.rows
            .values()
            .filter(|r| r.file_id == file_id)
            .map(|r| r.map_id)
            .collect()
    }

    /// Every row, by map id.
    pub fn rows(&self) -> impl Iterator<Item = &MapFile> {
        self.rows.values()
    }

    /// Rows held.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether nothing is held.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Lines [`Self::parse`] skipped.
    #[must_use]
    pub const fn malformed(&self) -> usize {
        self.malformed
    }
}

fn parse_kryta_row(line: &str) -> Option<MapFile> {
    let mut f = line.split('\t');
    let map_id: u16 = f.next()?.trim().parse().ok().filter(|&m| m != 0)?;
    let file_id: u32 = f.next()?.trim().parse().ok().filter(|&id| id != 0)?;
    f.next().is_none().then_some(MapFile {
        map_id,
        file_id,
        source: Source::Kryta,
        build: 0,
    })
}

fn parse_row(line: &str) -> Option<MapFile> {
    let mut f = line.split('\t');
    let row = MapFile {
        map_id: f.next()?.trim().parse().ok()?,
        file_id: f.next()?.trim().parse().ok()?,
        source: Source::from_word(f.next()?.trim())?,
        build: f.next()?.trim().parse().ok()?,
    };
    f.next().is_none().then_some(row)
}

/// What the sweep wants sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SweepCommand {
    /// `CtoS 146` with this mask.
    RequestBatch(Vec<u8>),
    /// `CtoS 147` for this mission.
    RequestManifest(u16),
}

/// Why the sweep ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SweepEnd {
    /// A batch listed no mission the mask lacked: everything was asked.
    Complete,
    /// No batch within [`ANSWER_TIMEOUT`], or [`MAX_SKIPS_IN_ROW`] manifests
    /// unanswered in a row.
    Timeout,
    /// The link failed or closed ([`Sweep::fail`]).
    Error,
    /// [`MAX_REQUESTS`] were sent.
    Limit,
}

/// What the sweep is waiting for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Waiting {
    /// Nothing sent yet.
    Start,
    /// A `146` is out.
    Batch,
    /// A `147` for this mission is out.
    Manifest(u16),
    /// Free to send the next request.
    Idle,
}

/// The prefetch sweep, sans-IO: feed it the link's messages and the clock,
/// send what [`Sweep::poll`] returns.
#[derive(Debug)]
pub struct Sweep {
    mask: [u8; MASK_BYTES],
    queue: VecDeque<u16>,
    queued: BTreeSet<u16>,
    waiting: Waiting,
    since: Option<Instant>,
    last_send: Option<Instant>,
    sent: usize,
    skipped: usize,
    skips_in_row: usize,
    end: Option<SweepEnd>,
}

impl Default for Sweep {
    fn default() -> Self {
        Self::new()
    }
}

impl Sweep {
    /// An empty mask: every mission is stale, as for a fresh client cache.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            mask: [0; MASK_BYTES],
            queue: VecDeque::new(),
            queued: BTreeSet::new(),
            waiting: Waiting::Start,
            since: None,
            last_send: None,
            sent: 0,
            skipped: 0,
            skips_in_row: 0,
            end: None,
        }
    }

    /// A sweep whose mask already marks `known` (missions a previous run
    /// recorded), so the server lists only the missions still missing.
    #[must_use]
    pub fn with_known(known: impl IntoIterator<Item = u16>) -> Self {
        let mut sweep = Self::new();
        for mission in known {
            sweep.mark(mission);
        }
        sweep
    }

    /// Missions skipped because their manifest never came.
    #[must_use]
    pub const fn skipped(&self) -> usize {
        self.skipped
    }

    /// Why it ended, once it has.
    #[must_use]
    pub const fn end(&self) -> Option<SweepEnd> {
        self.end
    }

    /// Requests sent.
    #[must_use]
    pub const fn sent(&self) -> usize {
        self.sent
    }

    /// The link failed or closed.
    pub fn fail(&mut self) {
        self.end.get_or_insert(SweepEnd::Error);
    }

    /// One of the link's messages.
    pub fn observe(&mut self, message: &JoinMessage, now: Instant) {
        match message {
            JoinMessage::PrefetchBatch(entries) if self.waiting == Waiting::Batch => {
                let before = self.queue.len();
                for &(mission, _) in entries {
                    if !self.marked(mission) && self.queued.insert(mission) {
                        self.queue.push_back(mission);
                    }
                }
                if self.queue.len() == before {
                    self.end.get_or_insert(SweepEnd::Complete);
                }
                self.answered(now);
            }
            JoinMessage::Manifest {
                kind: 3, mission, ..
            } => {
                self.mark(*mission);
                if self.waiting == Waiting::Manifest(*mission) {
                    self.skips_in_row = 0;
                    self.answered(now);
                }
            }
            _ => {}
        }
    }

    /// The next request, or `None` (not yet, or ended).
    pub fn poll(&mut self, now: Instant) -> Option<SweepCommand> {
        if self.end.is_some() {
            return None;
        }
        let waited = self
            .since
            .map_or(Duration::ZERO, |t| now.saturating_duration_since(t));
        match self.waiting {
            Waiting::Batch => {
                if waited >= ANSWER_TIMEOUT {
                    self.end = Some(SweepEnd::Timeout);
                }
                return None;
            }
            Waiting::Manifest(mission) => {
                if waited < MANIFEST_TIMEOUT {
                    return None;
                }
                self.mark(mission);
                self.skipped = self.skipped.saturating_add(1);
                self.skips_in_row = self.skips_in_row.saturating_add(1);
                self.waiting = Waiting::Idle;
                if self.skips_in_row >= MAX_SKIPS_IN_ROW {
                    self.end = Some(SweepEnd::Timeout);
                    return None;
                }
            }
            Waiting::Start | Waiting::Idle => {}
        }
        if self
            .last_send
            .is_some_and(|t| now.saturating_duration_since(t) < PACE)
        {
            return None;
        }
        if self.sent >= MAX_REQUESTS {
            self.end = Some(SweepEnd::Limit);
            return None;
        }
        let command = if let Some(mission) = self.queue.pop_front() {
            self.waiting = Waiting::Manifest(mission);
            SweepCommand::RequestManifest(mission)
        } else {
            self.waiting = Waiting::Batch;
            SweepCommand::RequestBatch(self.mask.to_vec())
        };
        self.sent = self.sent.saturating_add(1);
        self.last_send = Some(now);
        self.since = Some(now);
        Some(command)
    }

    fn answered(&mut self, now: Instant) {
        self.waiting = Waiting::Idle;
        self.since = Some(now);
    }

    fn marked(&self, mission: u16) -> bool {
        let (byte, bit) = (usize::from(mission >> 3), mission & 7);
        self.mask.get(byte).is_some_and(|b| b & (1 << bit) != 0)
    }

    fn mark(&mut self, mission: u16) {
        let (byte, bit) = (usize::from(mission >> 3), mission & 7);
        if let Some(b) = self.mask.get_mut(byte) {
            *b |= 1 << bit;
        }
    }
}

#[cfg(test)]
mod tests;
