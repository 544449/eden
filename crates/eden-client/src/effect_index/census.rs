//! The Effect viewer's census ([`super::Uses`]): the prop placements of every
//! map, the labelled weapons, and the emitters of each model file they and
//! the tables name. OURS; read on a worker, nothing cached on disk.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use eden_store::AssetSource;

use super::Emitters;
use crate::armory::Catalog;
use crate::props::index::PropIndex;

/// Each model file the read maps of `maps` place, with those maps and their
/// instance counts (`maps` order kept per file, a repeated map once).
#[must_use]
pub fn placed(index: &PropIndex, maps: &[u32]) -> BTreeMap<u32, Vec<(u32, usize)>> {
    let mut out: BTreeMap<u32, Vec<(u32, usize)>> = BTreeMap::new();
    let mut seen = std::collections::BTreeSet::new();
    for &map in maps.iter().filter(|m| seen.insert(**m)) {
        let Some(read) = index.map(map) else {
            continue;
        };
        let mut counts: BTreeMap<u32, usize> = BTreeMap::new();
        for placement in &read.placements {
            let count = counts.entry(placement.model).or_default();
            *count = count.saturating_add(1);
        }
        for (model, count) in counts {
            out.entry(model).or_default().push((map, count));
        }
    }
    out
}

/// The labelled weapons by model file (a weapon piece's model is its file).
#[must_use]
pub fn weapons(catalog: &Catalog) -> BTreeMap<u32, Vec<String>> {
    let mut out: BTreeMap<u32, Vec<String>> = BTreeMap::new();
    for piece in catalog.pieces() {
        if let (true, Some(label)) = (piece.kind.is_weapon(), piece.label.as_ref()) {
            out.entry(piece.model).or_default().push(label.clone());
        }
    }
    out
}

/// How far [`run`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// Maps read of how many.
    Maps(usize, usize),
    /// Reading the emitters of this many files.
    Files(usize),
}

/// What [`run`] took, seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Timings {
    /// The maps' placements.
    pub maps: f32,
    /// The files' emitters.
    pub files: f32,
    /// Files read.
    pub file_count: usize,
    /// Maps listed, and of them those that would not read.
    pub map_count: usize,
    /// See [`Self::map_count`].
    pub maps_failed: usize,
}

/// How often [`run`] looks at the map read.
const MAP_POLL: std::time::Duration = std::time::Duration::from_millis(50);

/// The whole census: the placements of `maps`, the labelled weapons, then
/// the emitters of every file they and `table_files` name, telling
/// `progress` as it goes. Blocks; run it on a worker.
pub fn run(
    source: &std::sync::Arc<dyn AssetSource>,
    maps: &[u32],
    table_files: &[u32],
    progress: &dyn Fn(Progress),
) -> (super::Uses, Timings) {
    let started = std::time::Instant::now();
    let build =
        crate::props::index::PropIndexBuild::start(std::sync::Arc::clone(source), maps.to_vec());
    loop {
        let now = build.progress();
        progress(Progress::Maps(now.read, now.total));
        if now.done {
            break;
        }
        std::thread::sleep(MAP_POLL);
    }
    let props = build.snapshot();
    let maps_failed = props.failed().len();
    let maps_secs = started.elapsed().as_secs_f32();
    let placed = placed(&props, maps);
    let items = Catalog::labelled().map_or_default(|c| weapons(&c));
    let mut files: Vec<u32> = table_files
        .iter()
        .copied()
        .chain(placed.keys().copied())
        .chain(items.keys().copied())
        .filter(|&f| f != 0)
        .collect();
    files.sort_unstable();
    files.dedup();
    progress(Progress::Files(files.len()));
    let files_started = std::time::Instant::now();
    #[allow(clippy::integer_division, reason = "half the cores, rounded down")]
    let workers = std::thread::available_parallelism()
        .map_or(1, |n| n.get() / 2)
        .max(1);
    let emitters = read_emitters(source.as_ref(), &files, workers);
    let timings = Timings {
        maps: maps_secs,
        files: files_started.elapsed().as_secs_f32(),
        file_count: files.len(),
        map_count: maps.len(),
        maps_failed,
    };
    (
        super::Uses {
            maps: placed,
            items,
            emitters,
        },
        timings,
    )
}

/// The emitters of each of `files` that reads (one with no geometry is left
/// out), on up to `workers` threads.
#[must_use]
pub fn read_emitters(
    source: &dyn AssetSource,
    files: &[u32],
    workers: usize,
) -> BTreeMap<u32, Emitters> {
    let next = AtomicUsize::new(0);
    let out = Mutex::new(BTreeMap::new());
    std::thread::scope(|scope| {
        for _ in 0..workers.clamp(1, files.len().max(1)) {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&file) = files.get(i) else {
                        break;
                    };
                    let Some((clouds, bolts)) = crate::geometry::fetch_runtime_form(source, file)
                        .ok()
                        .and_then(|form| crate::geometry::model_emitter_records(&form))
                    else {
                        continue;
                    };
                    let emitters = Emitters::of(clouds.as_ref(), bolts.len());
                    if let Ok(mut out) = out.lock() {
                        out.insert(file, emitters);
                    }
                }
            });
        }
    });
    out.into_inner().unwrap_or_default()
}
