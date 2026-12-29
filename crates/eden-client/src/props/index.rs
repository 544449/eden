//! The all-maps prop index: which maps place a model, and where
//! (the explorer's "find on other maps").
//!
//! **Placements only.** Each map is read through the map load's own `Props`
//! path (`crate::map_content::geometry::props_table_and_tags`: the container, the
//! variant-0 instance array, the variant-1 path table, section 4's tags). No
//! model, texture, mesh or scene is touched, so a map costs one map-file fetch
//! and two small decodes.
//!
//! **Built in the background, on the first cross-map search.** The caller
//! holds a [`PropIndexBuild`] (from [`crate::map_content::geometry::MapLoader::prop_index`])
//! and polls it each frame: [`PropIndexBuild::progress`] says how many maps
//! are read, and [`PropIndexBuild::maps_with`] / [`PropIndexBuild::instances`]
//! answer from the maps read so far. A second search asks the same handle.
//! Dropping the handle stops the workers after the map each is on.
//!
//! **No cache**: the index lives as long as the handle.
//!
//! Eden-original (OURS): the client keeps no cross-map index.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use eden_store::AssetSource;

#[cfg(test)]
mod tests;

/// The most worker threads one build runs. The archive serialises its reads
/// (`eden_store::LegacyArchiveSource`, one lock over the seek and CRC) and
/// decompresses outside the lock, so a few workers overlap the decompression;
/// more only queue on the lock and slow the map view's own loads.
pub const MAX_WORKERS: usize = 4;

/// One prop placed on a map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapPlacement {
    /// The model's `.dat` file id (the path table's entry).
    pub model: u32,
    /// The instance's index in the map's `Props` array (what the map view's
    /// `PartOrigin::instance` and triage name).
    pub instance: usize,
    /// The instance's position, world units.
    pub position: [f32; 3],
    /// Its section-4 tag, when the map tags it.
    pub tag: Option<u16>,
}

/// One map's placements, sorted by `(model, instance)`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MapPlacements {
    /// Every instance whose path-table entry names a file id.
    pub placements: Vec<MapPlacement>,
    /// Instances whose entry is past the table or a real filename, which name
    /// no file id (none on retail; `map_content::geometry::props_path_table`).
    pub unnamed: usize,
}

/// Reads map `map`'s prop placements.
///
/// # Errors
///
/// The map load's reasons: the fetch failed, not a map container, no props
/// chunk, the props would not decode, no path table.
pub fn read_map_placements(
    source: &dyn AssetSource,
    map: u32,
) -> Result<MapPlacements, &'static str> {
    let (props, table, tags) = crate::map_content::geometry::props_table_and_tags(source, map)?;
    Ok(placements_of(&props.props, &table, &tags))
}

/// [`read_map_placements`] past the decode: each instance resolved through
/// `table`, tagged by the LAST section-4 record naming it: the client stores
/// each record's tag into the prop in file order, so a later record overwrites
/// an earlier one (both stay findable by tag).
fn placements_of(
    props: &[eden_assets::map::PropInstance],
    table: &[Option<u32>],
    tags: &[(u16, usize)],
) -> MapPlacements {
    let mut last_tag: BTreeMap<usize, u16> = BTreeMap::new();
    for &(tag, instance) in tags {
        last_tag.insert(instance, tag);
    }
    let mut out = MapPlacements::default();
    for (instance, prop) in props.iter().enumerate() {
        match table
            .get(usize::from(prop.filename_index))
            .copied()
            .flatten()
        {
            Some(model) => out.placements.push(MapPlacement {
                model,
                instance,
                position: prop.position,
                tag: last_tag.get(&instance).copied(),
            }),
            None => out.unnamed = out.unnamed.saturating_add(1),
        }
    }
    out.placements.sort_by_key(|p| (p.model, p.instance));
    out
}

/// The index: every read map's placements, and the maps that would not read.
#[derive(Clone, Debug, Default)]
pub struct PropIndex {
    maps: BTreeMap<u32, MapPlacements>,
    failed: BTreeMap<u32, &'static str>,
}

impl PropIndex {
    /// Files map `map`'s read. A map read twice keeps the later read.
    pub fn insert(&mut self, map: u32, read: Result<MapPlacements, &'static str>) {
        match read {
            Ok(mut placements) => {
                placements.placements.sort_by_key(|p| (p.model, p.instance));
                self.failed.remove(&map);
                self.maps.insert(map, placements);
            }
            Err(reason) => {
                self.maps.remove(&map);
                self.failed.insert(map, reason);
            }
        }
    }

    /// The maps placing `model`, with each one's instance count, by map id.
    #[must_use]
    pub fn maps_with(&self, model: u32) -> Vec<(u32, usize)> {
        self.maps
            .iter()
            .filter_map(|(&map, read)| {
                let count = model_range(&read.placements, model).len();
                (count > 0).then_some((map, count))
            })
            .collect()
    }

    /// Map `map`'s instances of `model`, by instance index. Empty for a map
    /// not read (yet) or not placing it.
    #[must_use]
    pub fn instances(&self, map: u32, model: u32) -> Vec<MapPlacement> {
        self.maps.get(&map).map_or_default(|read| {
            read.placements
                .get(model_range(&read.placements, model))
                .map_or_else(Vec::new, <[MapPlacement]>::to_vec)
        })
    }

    /// Map `map`'s read, when it read.
    #[must_use]
    pub fn map(&self, map: u32) -> Option<&MapPlacements> {
        self.maps.get(&map)
    }

    /// The maps that would not read, with the reason, by map id.
    #[must_use]
    pub fn failed(&self) -> Vec<(u32, &'static str)> {
        self.failed.iter().map(|(&map, &why)| (map, why)).collect()
    }

    /// Maps read, placed or failed.
    #[must_use]
    pub fn len(&self) -> usize {
        self.maps.len().saturating_add(self.failed.len())
    }

    /// No map read yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The index range of `model` in `placements` (sorted by model).
fn model_range(placements: &[MapPlacement], model: u32) -> std::ops::Range<usize> {
    let start = placements.partition_point(|p| p.model < model);
    let end = placements.partition_point(|p| p.model <= model);
    start..end
}

/// A build's progress, for the search's progress line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PropIndexProgress {
    /// Maps read (placed or failed).
    pub read: usize,
    /// Maps asked for (duplicates dropped).
    pub total: usize,
    /// Every worker has stopped: the index is complete, or as complete as it
    /// will get (`read < total` only if a worker could not start or stopped).
    pub done: bool,
}

/// What the workers and the handle share.
#[derive(Debug)]
struct Shared {
    index: Mutex<PropIndex>,
    /// The next map to take, an index into `maps`.
    next: AtomicUsize,
    read: AtomicUsize,
    workers_left: AtomicUsize,
    stop: AtomicBool,
    maps: Vec<u32>,
}

impl Shared {
    fn index(&self) -> std::sync::MutexGuard<'_, PropIndex> {
        self.index.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// One worker: takes maps until none are left or the handle is dropped.
    fn work(&self, source: &dyn AssetSource) {
        let _leaving = Leaving(&self.workers_left);
        while !self.stop.load(Ordering::Relaxed) {
            let at = self.next.fetch_add(1, Ordering::Relaxed);
            let Some(&map) = self.maps.get(at) else { break };
            let read = read_map_placements(source, map);
            if let Err(reason) = read {
                tracing::debug!(map, reason, "prop index: map skipped");
            }
            self.index().insert(map, read);
            self.read.fetch_add(1, Ordering::Release);
        }
    }
}

/// Counts a worker out on every exit, a panic included, so `done` comes.
struct Leaving<'a>(&'a AtomicUsize);

impl Drop for Leaving<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// A background build of the [`PropIndex`] and the handle to poll it.
#[derive(Debug)]
pub struct PropIndexBuild {
    shared: Arc<Shared>,
}

impl PropIndexBuild {
    /// Starts reading `maps` (duplicates dropped, the given order kept) on
    /// up to [`MAX_WORKERS`] threads. Returns at once.
    #[must_use]
    pub fn start(source: Arc<dyn AssetSource>, maps: Vec<u32>) -> Self {
        let mut seen = std::collections::BTreeSet::new();
        let maps: Vec<u32> = maps.into_iter().filter(|map| seen.insert(*map)).collect();
        #[allow(clippy::integer_division, reason = "half the cores, rounded down")]
        let workers = std::thread::available_parallelism()
            .map_or(1, |n| n.get() / 2)
            .clamp(1, MAX_WORKERS)
            .min(maps.len().max(1));
        let shared = Arc::new(Shared {
            index: Mutex::new(PropIndex::default()),
            next: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
            workers_left: AtomicUsize::new(workers),
            stop: AtomicBool::new(false),
            maps,
        });
        // Each worker its own handle; the last takes `source` itself.
        for (n, source) in (0..workers).zip(std::iter::repeat_n(source, workers)) {
            let worker = Arc::clone(&shared);
            let spawned = std::thread::Builder::new()
                .name(format!("prop-index-{n}"))
                .spawn(move || worker.work(source.as_ref()));
            if let Err(error) = spawned {
                tracing::warn!(%error, "prop index: a worker would not start");
                shared.workers_left.fetch_sub(1, Ordering::AcqRel);
            }
        }
        Self { shared }
    }

    /// Maps read of how many, and whether the build has stopped.
    #[must_use]
    pub fn progress(&self) -> PropIndexProgress {
        let done = self.shared.workers_left.load(Ordering::Acquire) == 0;
        PropIndexProgress {
            read: self.shared.read.load(Ordering::Acquire),
            total: self.shared.maps.len(),
            done,
        }
    }

    /// [`PropIndex::maps_with`] over the maps read so far.
    #[must_use]
    pub fn maps_with(&self, model: u32) -> Vec<(u32, usize)> {
        self.shared.index().maps_with(model)
    }

    /// [`PropIndex::instances`] over the maps read so far.
    #[must_use]
    pub fn instances(&self, map: u32, model: u32) -> Vec<MapPlacement> {
        self.shared.index().instances(map, model)
    }

    /// [`PropIndex::failed`] so far.
    #[must_use]
    pub fn failed(&self) -> Vec<(u32, &'static str)> {
        self.shared.index().failed()
    }

    /// A copy of the index as read so far (a test or a dump; the frame wants
    /// the two queries).
    #[must_use]
    pub fn snapshot(&self) -> PropIndex {
        self.shared.index().clone()
    }
}

impl Drop for PropIndexBuild {
    /// Stops the workers after the map each is on; nothing waits for them.
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}
