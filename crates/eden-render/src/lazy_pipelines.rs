//! Pipelines built the first time a record asks: inside the record (a
//! one-frame shot, which must draw everything it is given), or on a worker
//! with the draw skipped until it is ready (a window,
//! where 65 pipelines were once built inside records).
//!
//! The mesh pipelines have their own registry (`mesh::registry`,
//! `MeshPipelines::ready_or_build`); this is the same rule for the passes
//! that keep their own caches: the shadow casters and the particles.
//!
//! Eden-original.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::sync::{Arc, Mutex, MutexGuard};

use vulkano::pipeline::GraphicsPipeline;

use crate::error::RenderError;
use crate::mesh::registry::{BuildMark, BuildSite, MeshPipelines};

/// A build: the pipeline, or the device's refusal.
pub(crate) type Build = Box<dyn FnOnce() -> Result<Arc<GraphicsPipeline>, RenderError> + Send>;

/// One pass's pipelines by key, and the keys a worker is building.
#[derive(Debug)]
pub(crate) struct LazyPipelines<K> {
    ready: Arc<Mutex<HashMap<K, Arc<GraphicsPipeline>>>>,
    started: Arc<Mutex<HashSet<K>>>,
    /// Keys whose background build failed or panicked: never started again.
    failed: Arc<Mutex<HashSet<K>>>,
    /// Build on a worker ([`LazyPipelines::set_background`]); `None`: as the
    /// device says (`MeshPipelines::records_off_thread`).
    background: Option<bool>,
    /// The pass, for [`crate::PipelineStats::last_in_record`].
    pass: &'static str,
}

impl<K> LazyPipelines<K> {
    /// An empty cache for the pass named `pass`.
    pub(crate) fn named(pass: &'static str) -> Self {
        Self {
            ready: Arc::default(),
            started: Arc::default(),
            failed: Arc::default(),
            background: None,
            pass,
        }
    }

    /// The same cache, shared: a build either one makes is the other's
    /// (`crate::shadow::store`). Its own background setting.
    pub(crate) fn shared(&self) -> Self {
        Self {
            ready: Arc::clone(&self.ready),
            started: Arc::clone(&self.started),
            failed: Arc::clone(&self.failed),
            background: self.background,
            pass: self.pass,
        }
    }

    /// An empty cache with this one's settings: its pipelines are for a
    /// subpass the pass left (`crate::antialias`). A build still running for
    /// the old one lands in the old cache.
    pub(crate) fn emptied(&self) -> Self {
        Self {
            background: self.background,
            ..Self::named(self.pass)
        }
    }
}

/// Locks `mutex`, taking the data back from a poisoned lock: a cache entry is
/// whole or absent.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl<K: Clone + Eq + Hash + Send + 'static> LazyPipelines<K> {
    /// Builds a record's misses on a worker (`true`, the window) or inside
    /// the record (`false`, the default).
    pub(crate) const fn set_background(&mut self, on: bool) {
        self.background = Some(on);
    }

    /// What [`LazyPipelines::set_background`] last set (`None`: never).
    pub(crate) const fn background(&self) -> Option<bool> {
        self.background
    }

    /// `key`'s pipeline when it is built.
    pub(crate) fn get(&self, key: &K) -> Option<Arc<GraphicsPipeline>> {
        lock(&self.ready).get(key).cloned()
    }

    /// Whether a worker still builds `key`'s pipeline; not one whose build
    /// failed.
    pub(crate) fn builds(&self, key: &K) -> bool {
        lock(&self.started).contains(key)
    }

    /// `key`'s pipeline: the built one, or `build` run now (at `site`, a
    /// load or an inline record) or, in the background mode and from a record,
    /// on a worker, `None` until it is ready. `counter` is the device's build
    /// counter.
    ///
    /// # Errors
    ///
    /// The build's, inline (a background build is queued,
    /// [`crate::build_queue`], and cannot fail to start).
    pub(crate) fn get_or_build(
        &self,
        key: K,
        (counter, site): (&Arc<MeshPipelines>, BuildSite),
        build: Build,
    ) -> Result<Option<Arc<GraphicsPipeline>>, RenderError> {
        if let Some(pipeline) = self.get(&key) {
            return Ok(Some(pipeline));
        }
        let background = self
            .background
            .unwrap_or_else(|| counter.records_off_thread());
        if !background || site == BuildSite::Load {
            let started = std::time::Instant::now();
            let pipeline = build()?;
            counter.note_build_by(site, started.elapsed(), self.pass);
            lock(&self.ready).insert(key, Arc::clone(&pipeline));
            return Ok(Some(pipeline));
        }
        if lock(&self.failed).contains(&key) || !lock(&self.started).insert(key.clone()) {
            return Ok(None);
        }
        let (ready, started, failed, counter, pass) = (
            Arc::clone(&self.ready),
            Arc::clone(&self.started),
            Arc::clone(&self.failed),
            Arc::clone(counter),
            self.pass,
        );
        let tag = crate::build_queue::tag(pass, &key);
        let job = move || {
            let began = std::time::Instant::now();
            // A failed or panicking build marks the key failed: its draws
            // stay skipped and no worker is started for it again.
            let mark = BuildMark::new(key.clone(), &started, &failed);
            match build() {
                Ok(pipeline) => {
                    counter.note_build_by(BuildSite::Background, began.elapsed(), pass);
                    lock(&ready).insert(key, pipeline);
                    mark.done();
                }
                Err(error) => tracing::warn!(
                    %error,
                    pass,
                    "a background pipeline build failed; it is not retried"
                ),
            }
        };
        crate::build_queue::global().push(
            tag,
            crate::build_queue::Level::Waited,
            pass,
            Box::new(job),
        );
        Ok(None)
    }
}
