//! **The shadow passes' caster pipelines, kept on the device**
//! across shadow maps. A shadow-mode toggle (`WindowUi::set_shadow_mode`)
//! builds a new [`super::ShadowMap`] (and, in DYNAMIC, a new contact prepass
//! and transmit pass); with an empty pipeline cache each, every toggle would
//! rebuild the caster pipelines (~68 on map 390278, 300 to 1,300 ms). They are
//! asked for here, by family, and a later map shares the earlier one's cache.
//!
//! A pipeline built for one map's render pass serves the next one's: the
//! passes are rebuilt with the same attachments (format, samples, load and
//! store ops), so they are compatible, which is what binding a pipeline
//! inside a render pass requires. The family carries everything else the
//! build reads: whether the pass writes normals (the prepass), the
//! caster biases, and the depth clamp ([`super::settings::ShadowSettings::pancake`]).
//!
//! Eden-original.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::lazy_pipelines::LazyPipelines;

/// What a caster pipeline's build reads besides its key and the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Family {
    /// The pass writes the prepass's normals.
    pub(crate) normals: bool,
    /// [`super::settings::ShadowSettings::depth_bias`]'s bits.
    pub(crate) depth_bias: u32,
    /// [`super::settings::ShadowSettings::slope_bias`]'s bits.
    pub(crate) slope_bias: u32,
    /// [`super::settings::ShadowSettings::pancake`] as the map resolved it.
    pub(crate) pancake: bool,
}

impl Family {
    /// The family of a map built with `settings` (pancake already resolved
    /// against the device) and `normals`.
    pub(crate) const fn of(settings: &super::settings::ShadowSettings, normals: bool) -> Self {
        Self {
            normals,
            depth_bias: settings.depth_bias.to_bits(),
            slope_bias: settings.slope_bias.to_bits(),
            pancake: settings.pancake,
        }
    }
}

/// The device's shadow caster caches, one per family and pass.
#[derive(Debug, Default)]
pub(crate) struct ShadowPipelineStore {
    casters: Mutex<HashMap<Family, LazyPipelines<super::caster::CasterKey>>>,
    indirect: Mutex<HashMap<Family, LazyPipelines<super::indirect::IndirectKey>>>,
    /// Keyed on the depth clamp alone: the transmit pass has no bias.
    transmit: Mutex<HashMap<bool, LazyPipelines<super::caster::CasterKey>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ShadowPipelineStore {
    /// The bound caster pipelines' cache for `family` (the terrain
    /// caster's only), shared with every map of it.
    pub(crate) fn casters(&self, family: Family) -> LazyPipelines<super::caster::CasterKey> {
        lock(&self.casters)
            .entry(family)
            .or_insert_with(|| LazyPipelines::named("shadow casters"))
            .shared()
    }

    /// The indirect casters' cache for `family`.
    pub(crate) fn indirect(&self, family: Family) -> LazyPipelines<super::indirect::IndirectKey> {
        lock(&self.indirect)
            .entry(family)
            .or_insert_with(|| LazyPipelines::named("indirect shadow casters"))
            .shared()
    }

    /// The translucent casters' cache under `pancake`.
    pub(crate) fn transmit(&self, pancake: bool) -> LazyPipelines<super::caster::CasterKey> {
        lock(&self.transmit)
            .entry(pancake)
            .or_insert_with(|| LazyPipelines::named("translucent shadow casters"))
            .shared()
    }
}
