//! The decoded resources players share, kept for the session.
//!
//! Every player is its own `AgentKind` (appearance and worn pieces), but the
//! files behind them repeat: one skeleton file per profession, its `0x0FA8`
//! additional animation files, the base body, face and hair parts, the
//! popular armour, and the source images their atlases blit. Measured
//! (24 players, Debug): ~75 % of a 150-200 ms
//! load was expanding the same skeleton and part files again (skeleton
//! 48 ms, geometry 47 ms, additional files 35 ms median) and ~19 ms decoding
//! the same atlas sources again.
//!
//! Assumed: the client keeps a loaded model by file id and hands it out again,
//! and its texture loads go through the same file cache. Eden keeps what its
//! loader already produces, by file id. Each map opens its own loader (its
//! source then has the files fetched since the last one); a session's loaders
//! share one cache ([`SharedDecodes`]), so the party is not decoded again on
//! each map:
//!
//! | cache | key | what the value depends on besides the key |
//! |---|---|---|
//! | composite data | (the one file) | nothing |
//! | runtime forms | file id | the loaders' source chain (one per cache) |
//! | skeleton chunks | file id | the runtime form |
//! | additional animation files' `0x0FA1` | file id | the source; kept from the skeleton merge that expanded them |
//! | atlas source images | file id | `DEFAULT_DIMENSION_CAP` (a constant) |
//! | part textures | file id | as atlas source images (`decode_base_textures`) |
//! | cape emblems | the tabard | its source images; the `EMBLEM_LIMIT` most recent |
//!
//! The last three show the enabled texture packs' pictures, so a change of the
//! pack list empties them ([`LoadCache::follow_mods`]).
//!
//! Loading stays on the frame thread; this only
//! stops it repeating work. Bounded by bytes, least recently used first out.
//!
//! **The additional animation files are expanded once, by the merge.** A
//! skeleton file's `0x0BBD` merge expands every file it names, and the model
//! then loads the `0x0FA8` ones — the same files, for all 20 player
//! skeletons, which were expanded a second time. The merge's
//! expansions are kept (`fetch_runtime_form_keeping`) and the model takes them.
//!
//! **The warm-up** ([`super::warmup`]) hands finished skeleton forms in over a
//! channel this drains before every lookup; a form still in flight is computed
//! here as before, never waited for.
//!
//! [`AgentLoader`]: super::AgentLoader

use std::collections::HashMap;
use std::sync::Arc;

use eden_assets::composite::emblem::GuildTabard;
use eden_assets::composite::{COMPOSITE_DATA_FILE_ID, CompositeData};
use eden_store::AssetSource;

use super::AgentModelError;
use super::load_phases::{LoadPhases, SourcePhases};
use super::warmup::{WarmFeed, WarmForm};
use crate::geometry::{
    CharacterAtlas, FormError, RuntimeForm, SourceImage, fetch, fetch_runtime_form,
    fetch_runtime_form_keeping, load_rgba_timed,
};
use crate::scene::geometry::SceneTexture;

/// Runtime forms kept, in bytes. The survey's 24 players (10 skeleton files,
/// 99 part files) held 15.8 MB.
const FORM_BUDGET: usize = 64 << 20;
/// Decoded atlas source images kept, in bytes (`R8G8B8A8`): the survey held
/// 211 images, 43.7 MB.
const IMAGE_BUDGET: usize = 64 << 20;
/// Skeleton chunks kept, in bytes. The survey's 10 professions' skeletons
/// and their additional animation files held 148 chunks, 72.1 MB (shared
/// with the models, which held a copy each before); the additional files
/// are [`ADDITIONAL_BUDGET`]'s, and all 20 player skeleton
/// files' own forms measured 27 MB.
const SKELETON_BUDGET: usize = 64 << 20;

/// Additional animation files' `0x0FA1` kept, in bytes: the 20 player
/// skeleton files' 249 distinct ones measured 100 MB expanded,
/// every one of which the warm-up delivers.
const ADDITIONAL_BUDGET: usize = 160 << 20;

/// Part textures kept, in bytes (`R8G8B8A8`). Most are uploaded once by
/// file id anyway; a hit saves `decode_base_textures`' thread fan-out, which
/// measured 1 ms per player on an idle machine and 23-37 ms on one busy
/// building (release survey).
const TEXTURE_BUDGET: usize = 64 << 20;

/// Android's [`FORM_BUDGET`]; the five Android budgets keep 96 MiB in all, where
/// the desktop's 416 MiB got a phone OOM-killed.
const ANDROID_FORM_BUDGET: usize = 16 << 20;
/// Android's [`IMAGE_BUDGET`].
const ANDROID_IMAGE_BUDGET: usize = 16 << 20;
/// Android's [`SKELETON_BUDGET`].
const ANDROID_SKELETON_BUDGET: usize = 16 << 20;
/// Android's [`ADDITIONAL_BUDGET`].
const ANDROID_ADDITIONAL_BUDGET: usize = 32 << 20;
/// Android's [`TEXTURE_BUDGET`].
const ANDROID_TEXTURE_BUDGET: usize = 16 << 20;

/// The `(form, skeleton, additional, image, texture)` budgets of a build,
/// Android's or the desktop's.
const fn budgets(android: bool) -> [usize; 5] {
    if android {
        [
            ANDROID_FORM_BUDGET,
            ANDROID_SKELETON_BUDGET,
            ANDROID_ADDITIONAL_BUDGET,
            ANDROID_IMAGE_BUDGET,
            ANDROID_TEXTURE_BUDGET,
        ]
    } else {
        [
            FORM_BUDGET,
            SKELETON_BUDGET,
            ADDITIONAL_BUDGET,
            IMAGE_BUDGET,
            TEXTURE_BUDGET,
        ]
    }
}

/// Cape emblem atlases kept, one per tabard (256 x 128 `R8G8B8A8`, 128 KiB
/// each): a crowded outpost shows a few dozen guilds. Eden's choice.
pub(crate) const EMBLEM_LIMIT: usize = 64;

/// The skeleton file's `0x0FA1`, `0x0FA6` and `0x0FA8` chunks
/// (`model::skeleton_of`).
pub(crate) type SkeletonChunks = (Option<Arc<[u8]>>, Option<Arc<[u8]>>, Option<Arc<[u8]>>);

/// The bytes `chunks` hold.
fn chunks_len(chunks: &SkeletonChunks) -> usize {
    let len = |c: &Option<Arc<[u8]>>| c.as_deref().map_or(0, <[u8]>::len);
    len(&chunks.0)
        .saturating_add(len(&chunks.1))
        .saturating_add(len(&chunks.2))
}

/// Entries by file id, bounded by bytes, the least recently used evicted
/// first.
struct Bounded<V> {
    entries: HashMap<u32, (V, usize, u64)>,
    bytes: usize,
    budget: usize,
    clock: u64,
    hits: u64,
    misses: u64,
}

impl<V: Clone> Bounded<V> {
    fn new(budget: usize) -> Self {
        Self {
            entries: HashMap::new(),
            bytes: 0,
            budget,
            clock: 0,
            hits: 0,
            misses: 0,
        }
    }

    fn get(&mut self, id: u32) -> Option<V> {
        self.clock = self.clock.wrapping_add(1);
        let clock = self.clock;
        if let Some((value, _, used)) = self.entries.get_mut(&id) {
            *used = clock;
            self.hits = self.hits.saturating_add(1);
            Some(value.clone())
        } else {
            self.misses = self.misses.saturating_add(1);
            None
        }
    }

    /// Keeps `value` unless it alone is over the budget, evicting the least
    /// recently used entries to fit it.
    fn insert(&mut self, id: u32, value: V, bytes: usize) {
        if bytes > self.budget {
            return;
        }
        while self.bytes.saturating_add(bytes) > self.budget {
            let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, (_, _, used))| *used)
                .map(|(id, _)| *id)
            else {
                break;
            };
            if let Some((_, size, _)) = self.entries.remove(&oldest) {
                self.bytes = self.bytes.saturating_sub(size);
            }
        }
        if let Some((_, size, _)) = self.entries.insert(id, (value, bytes, self.clock)) {
            self.bytes = self.bytes.saturating_sub(size);
        }
        self.bytes = self.bytes.saturating_add(bytes);
    }

    fn contains(&self, id: u32) -> bool {
        self.entries.contains_key(&id)
    }

    fn stats(&self) -> CacheStats {
        CacheStats {
            entries: self.entries.len(),
            bytes: self.bytes,
            hits: self.hits,
            misses: self.misses,
        }
    }
}

/// One cache's size and use, for a report.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CacheStats {
    /// Entries held.
    pub entries: usize,
    /// Their bytes.
    pub bytes: usize,
    /// Lookups served.
    pub hits: u64,
    /// Lookups that decoded.
    pub misses: u64,
}

/// `LoadCache`'s caches, for a report.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LoadCacheStats {
    /// Runtime forms.
    pub forms: CacheStats,
    /// Skeleton chunks.
    pub skeletons: CacheStats,
    /// Additional animation files' `0x0FA1`.
    pub additional: CacheStats,
    /// Skeleton forms the warm-up handed in ([`super::warmup`]).
    pub warmed: usize,
    /// Atlas source images.
    pub images: CacheStats,
    /// Part textures.
    pub textures: CacheStats,
}

/// One [`LoadCache`] several loaders use in turn
/// ([`AgentLoader::share_decodes`](super::AgentLoader::share_decodes)): a
/// session holds it across its maps. Cloning shares it.
#[derive(Clone, Debug, Default)]
pub struct SharedDecodes(pub(super) Arc<std::sync::Mutex<LoadCache>>);

/// The session's shared decoded resources ([module docs](self)).
pub(crate) struct LoadCache {
    composite: Option<Arc<CompositeData>>,
    forms: Bounded<Arc<RuntimeForm>>,
    /// The warm-up's skeleton forms, out of [`Self::forms`]' eviction: a warm
    /// skeleton hit never touches `forms`, so they would age out first. The
    /// warm-up's set is fixed (20 player skeleton files, 27 MB).
    warm_forms: HashMap<u32, Arc<RuntimeForm>>,
    skeletons: Bounded<SkeletonChunks>,
    /// Additional animation files' `0x0FA1`, kept from the merge that
    /// expanded them ([module docs](self)).
    additional: Bounded<Arc<[u8]>>,
    /// A failure is not kept here, nor in `textures`, `skeletons` or
    /// `emblems`: the next load asks again, as [`Self::form`] does.
    images: Bounded<Arc<SourceImage>>,
    textures: Bounded<SceneTexture>,
    /// Each tabard's emblem atlas, once rendered; the oldest first out past
    /// [`EMBLEM_LIMIT`].
    emblems: Vec<(GuildTabard, CharacterAtlas)>,
    /// The warm-up's feed, drained before every lookup ([`super::warmup`]).
    warm: Option<WarmFeed>,
    /// How many forms it handed in.
    warmed: usize,
    /// The pack list's generation (`texmod_hook::generation`) the pictures
    /// were decoded under.
    mods: u64,
}

/// The sizes, not the texels.
impl std::fmt::Debug for LoadCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadCache")
            .field("composite", &self.composite.is_some())
            .field("stats", &self.stats())
            .finish_non_exhaustive()
    }
}

impl Default for LoadCache {
    fn default() -> Self {
        let [form, skeleton, additional, image, texture] = budgets(cfg!(target_os = "android"));
        Self {
            composite: None,
            forms: Bounded::new(form),
            warm_forms: HashMap::new(),
            skeletons: Bounded::new(skeleton),
            additional: Bounded::new(additional),
            images: Bounded::new(image),
            textures: Bounded::new(texture),
            emblems: Vec::new(),
            warm: None,
            warmed: 0,
            mods: 0,
        }
    }
}

impl LoadCache {
    /// The composite data file, fetched and parsed once.
    pub(crate) fn composite(
        &mut self,
        source: &dyn AssetSource,
    ) -> Result<Arc<CompositeData>, AgentModelError> {
        if let Some(data) = &self.composite {
            return Ok(Arc::clone(data));
        }
        let bytes = fetch(source, COMPOSITE_DATA_FILE_ID)
            .map_err(|_| AgentModelError::Composite("the composite data file will not fetch"))?;
        let data = CompositeData::parse(&bytes)
            .map_err(|_| AgentModelError::Composite("the composite data file will not parse"))?;
        let data = Arc::new(data);
        self.composite = Some(Arc::clone(&data));
        Ok(data)
    }

    /// `file_id`'s runtime form (`fetch_runtime_form`), expanded once. A
    /// failure is not kept: the next load asks again.
    pub(crate) fn form(
        &mut self,
        source: &dyn AssetSource,
        file_id: u32,
    ) -> Result<Arc<RuntimeForm>, FormError> {
        if let Some(form) = self.held_form(file_id) {
            return Ok(form);
        }
        let form = Arc::new(fetch_runtime_form(source, file_id)?);
        self.forms.insert(file_id, Arc::clone(&form), form.len());
        Ok(form)
    }

    /// `file_id`'s skeleton chunks, read once out of its runtime form by
    /// `read`. With `keep_form` the form is kept too (a skeleton file whose
    /// geometry is decoded next); an additional animation file's is not,
    /// since nothing reads it again.
    pub(crate) fn skeleton(
        &mut self,
        source: &dyn AssetSource,
        (file_id, keep_form): (u32, bool),
        read: impl FnOnce(u32, Option<&RuntimeForm>) -> SkeletonChunks,
    ) -> SkeletonChunks {
        self.drain_warm();
        if let Some(chunks) = self.skeletons.get(file_id) {
            return chunks;
        }
        let held = if keep_form {
            self.held_form(file_id)
        } else {
            None
        };
        // Expanded here: the additional files its merge expanded are kept
        // for `additional` (the model's `0x0FA8` loads next).
        let form = held.or_else(|| {
            let (form, kept) = fetch_runtime_form_keeping(source, file_id).ok()?;
            self.keep_additional(kept.into_iter().map(|(id, fa1)| (id, Arc::from(fa1))));
            let form = Arc::new(form);
            if keep_form {
                self.forms.insert(file_id, Arc::clone(&form), form.len());
            }
            Some(form)
        });
        let chunks = read(file_id, form.as_deref());
        if chunks.0.is_some() || chunks.1.is_some() || chunks.2.is_some() {
            self.skeletons
                .insert(file_id, chunks.clone(), chunks_len(&chunks));
        }
        chunks
    }

    /// `file_id`'s form if the warm-up delivered it or `forms` holds it.
    fn held_form(&mut self, file_id: u32) -> Option<Arc<RuntimeForm>> {
        match self.warm_forms.get(&file_id) {
            Some(form) => Some(Arc::clone(form)),
            None => self.forms.get(file_id),
        }
    }

    /// Additional animation file `file_id`'s `0x0FA1`: the one its skeleton's
    /// merge expanded, else read out of its own runtime form by `read`, as
    /// [`Self::skeleton`] reads one.
    pub(crate) fn additional(
        &mut self,
        source: &dyn AssetSource,
        file_id: u32,
        read: impl FnOnce(u32, Option<&RuntimeForm>) -> SkeletonChunks,
    ) -> Option<Arc<[u8]>> {
        self.drain_warm();
        if let Some(fa1) = self.additional.get(file_id) {
            return Some(fa1);
        }
        self.skeleton(source, (file_id, false), read).0
    }

    /// Keeps each additional file's `0x0FA1` not already held.
    fn keep_additional(&mut self, files: impl IntoIterator<Item = (u32, Arc<[u8]>)>) {
        for (id, fa1) in files {
            if !self.additional.contains(id) {
                let len = fa1.len();
                self.additional.insert(id, fa1, len);
            }
        }
    }

    /// Drops the pictures (images, textures, emblems) decoded under another
    /// pack list than `generation`'s; what no pack replaces stays.
    pub(crate) fn follow_mods(&mut self, generation: u64) {
        if self.mods == generation {
            return;
        }
        self.mods = generation;
        self.images = Bounded::new(self.images.budget);
        self.textures = Bounded::new(self.textures.budget);
        self.emblems.clear();
    }

    /// From now on, the warm-up's finished forms come in over `feed`.
    pub(crate) fn set_warm_feed(&mut self, feed: WarmFeed) {
        self.warm = Some(feed);
    }

    /// Takes in every form the warm-up has finished since the last lookup;
    /// what is already held stays as it is. Never waits.
    fn drain_warm(&mut self) {
        let Some(feed) = &self.warm else {
            return;
        };
        let finished: Vec<WarmForm> = feed.try_iter().collect();
        for warm in finished {
            self.warmed = self.warmed.saturating_add(1);
            self.warm_forms
                .entry(warm.file_id)
                .or_insert_with(|| Arc::clone(&warm.form));
            if !self.skeletons.contains(warm.file_id) {
                let len = chunks_len(&warm.chunks);
                self.skeletons.insert(warm.file_id, warm.chunks, len);
            }
            self.keep_additional(warm.additional);
        }
    }

    /// An atlas source image, decoded once; its cost (or its hit) added to
    /// `phases`.
    pub(crate) fn image(
        &mut self,
        source: &dyn AssetSource,
        file_id: u32,
        phases: &mut LoadPhases,
    ) -> Option<Arc<SourceImage>> {
        if let Some(image) = self.images.get(file_id) {
            phases.source_hits = phases.source_hits.saturating_add(1);
            return Some(image);
        }
        let mut split = SourcePhases::default();
        let image = load_rgba_timed(source, file_id, &mut split).map(Arc::new);
        phases.add_source(split);
        if let Some(image) = &image {
            self.images
                .insert(file_id, Arc::clone(image), image.pixels.len());
        }
        image
    }

    /// `tabard`'s emblem atlas, rendered by `render` until it renders once.
    pub(crate) fn emblem(
        &mut self,
        tabard: &GuildTabard,
        render: impl FnOnce() -> Option<CharacterAtlas>,
    ) -> Option<CharacterAtlas> {
        if let Some((_, atlas)) = self.emblems.iter().find(|(held, _)| held == tabard) {
            return Some(atlas.clone());
        }
        let atlas = render()?;
        if self.emblems.len() >= EMBLEM_LIMIT {
            self.emblems.remove(0);
        }
        self.emblems.push((*tabard, atlas.clone()));
        Some(atlas)
    }

    /// The caches' sizes and use.
    pub(crate) fn stats(&self) -> LoadCacheStats {
        LoadCacheStats {
            forms: self.forms.stats(),
            skeletons: self.skeletons.stats(),
            additional: self.additional.stats(),
            warmed: self.warmed,
            images: self.images.stats(),
            textures: self.textures.stats(),
        }
    }

    /// The textures `wanted` names, in its order, each decoded once
    /// (`decode_base_textures` for the ones not held); with the count that
    /// would not decode.
    pub(crate) fn textures(
        &mut self,
        source: &dyn AssetSource,
        wanted: &[u32],
    ) -> (Vec<SceneTexture>, usize) {
        let held: Vec<Option<SceneTexture>> =
            wanted.iter().map(|&id| self.textures.get(id)).collect();
        let missing: Vec<u32> = wanted
            .iter()
            .zip(&held)
            .filter(|(_, held)| held.is_none())
            .map(|(&id, _)| id)
            .collect();
        let decoded = if missing.is_empty() {
            Vec::new()
        } else {
            crate::scene::geometry::decode_base_textures(source, missing.clone()).0
        };
        for &id in &missing {
            if let Some(texture) = decoded.iter().find(|t| t.file_id() == id) {
                // The RGBA size whether or not it is expanded (a block texture
                // expands for a CPU reader): the budget's unit is unchanged.
                self.textures
                    .insert(id, texture.clone(), texture.rgba_len());
            }
        }
        let mut refused = 0usize;
        let out = wanted
            .iter()
            .zip(held)
            .filter_map(|(&id, held)| {
                let texture = held.or_else(|| decoded.iter().find(|t| t.file_id() == id).cloned());
                if texture.is_none() {
                    refused = refused.saturating_add(1);
                }
                texture
            })
            .collect();
        (out, refused)
    }
}

#[cfg(test)]
mod tests {

    /// The cache outlives its map: a pack list change drops the pictures it
    /// decoded, not the skeletons; the same list drops nothing.
    #[test]
    fn a_pack_list_change_drops_the_kept_pictures_alone() {
        let mut cache = super::LoadCache::default();
        let image = super::SourceImage {
            width: 1,
            height: 1,
            pixels: vec![0; 4],
            dxtn: false,
        };
        cache.images.insert(7, std::sync::Arc::new(image), 4);
        cache
            .additional
            .insert(8, std::sync::Arc::from([1_u8; 3]), 3);
        cache.follow_mods(0);
        assert!(cache.images.contains(7), "the list stands");
        cache.follow_mods(1);
        assert!(!cache.images.contains(7), "decoded under the old list");
        assert_eq!(cache.images.budget, super::IMAGE_BUDGET);
        assert!(cache.additional.contains(8), "no pack replaces a skeleton");
    }
}
