//! One map file, fetched once per load.
//!
//! A map load reads its map file from a dozen places -- terrain, props, wind,
//! sky, light, post, water, lamps, shore, surfaces, shiny, foliage -- and each
//! went to the source, which decompresses it every time (~12 times per load; on
//! 216012, 15 fetches at ~20 ms). A loader holds a [`MapFileMemo`] and hands
//! its readers a [`MemoSource`] for the map it is loading: the first fetch of
//! that id goes to the source and is kept, the rest are served from it. Every
//! other id passes through, uncached.

use std::sync::{Mutex, PoisonError};

use eden_assets::model::textures::{TextureRef, TextureTable};
use eden_core::AssetId;
use eden_store::{Asset, AssetSource, BoxFuture, Completion, FetchRequest, Presence, StoreError};

/// The last map file a loader fetched. Held until the next map replaces it.
#[derive(Debug, Default)]
pub struct MapFileMemo {
    held: Mutex<Option<Asset>>,
}

impl MapFileMemo {
    /// `inner`, with `file_id`'s fetch served from this memo after the first.
    pub fn source<'a>(&'a self, inner: &'a dyn AssetSource, file_id: u32) -> MemoSource<'a> {
        MemoSource {
            inner,
            memo: self,
            id: AssetId::from_raw(u64::from(file_id)),
        }
    }

    fn get(&self, id: AssetId) -> Option<Asset> {
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .filter(|held| held.id == id)
            .cloned()
    }

    fn keep(&self, asset: &Asset) {
        *self.held.lock().unwrap_or_else(PoisonError::into_inner) = Some(asset.clone());
    }
}

/// An [`AssetSource`] that serves one id out of a [`MapFileMemo`].
#[derive(Debug)]
pub struct MemoSource<'a> {
    inner: &'a dyn AssetSource,
    memo: &'a MapFileMemo,
    id: AssetId,
}

impl AssetSource for MemoSource<'_> {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        if req.id != self.id {
            // The old revision's stand-in id.
            if let Some(old) = crate::map_content::geometry::model_view::old_revision(req.id) {
                return Box::pin(async move { Ok(old) });
            }
            return self.inner.fetch(req);
        }
        if let Some(held) = self.memo.get(req.id) {
            return Box::pin(async move { Ok(held) });
        }
        if let Some(asset) = explore_override(req.id) {
            self.memo.keep(&asset);
            return Box::pin(async move { Ok(asset) });
        }
        Box::pin(async move {
            let asset = self.inner.fetch(req).await?;
            self.memo.keep(&asset);
            Ok(asset)
        })
    }

    fn probe(&self, id: AssetId) -> Presence {
        self.inner.probe(id)
    }

    fn fetch_many(
        &self,
        ids: Vec<AssetId>,
        out: std::sync::mpsc::SyncSender<Completion>,
    ) -> BoxFuture<'_, ()> {
        self.inner.fetch_many(ids, out)
    }
}

/// `EDEN_EXPLORE_MAP=<id>:<path>` (a developer
/// switch, OURS): map file `id` (decimal) is read from `path`, a bloated map
/// (an old revision run through `eden_assets::map::explore` and the bloat),
/// instead of the chain,
/// which holds the newer revision under the same id. Exploring old maps
/// only; unset, nothing changes.
fn explore_override(id: AssetId) -> Option<Asset> {
    let value = std::env::var("EDEN_EXPLORE_MAP").ok()?;
    let (file_id, path) = value.split_once(':')?;
    if AssetId::from_raw(file_id.parse().ok()?) != id {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    Some(Asset {
        id,
        bytes: bytes.into(),
        provenance: eden_store::Provenance::Fixture,
        verification: eden_store::Verification::Unchecked,
    })
}

/// `EDEN_EXPLORE_CONTAINER=<eden.container>` beside `EDEN_EXPLORE_MAP` (a
/// developer switch, OURS): the explored map's models
/// and textures are read from that container first (an old `-image` one, which
/// holds the OLD revision under each base id, as served), then `game_dat`. A
/// served `ATEX`/`ATTX` is expanded as the download path stores it; an old
/// model is converted (`eden_assets::model::explore`) and served only if it
/// then expands, else the id falls through to `game_dat`. An old model naming a
/// texture neither holds takes the current revision's textures
/// (`ExploreServed::current_textures`). `None` when either variable is unset:
/// nothing changes.
///
/// # Errors
///
/// [`StoreError`] if the container or the archive will not open.
pub fn explore_provisioning(
    game_dat: &std::path::Path,
) -> Option<Result<eden_store::ReadOnlyProvisioning, StoreError>> {
    std::env::var_os("EDEN_EXPLORE_MAP")?;
    let served = std::env::var_os("EDEN_EXPLORE_CONTAINER")?;
    let current = match eden_store::LegacyArchiveSource::open(game_dat) {
        Ok(current) => std::sync::Arc::new(current),
        Err(error) => return Some(Err(error)),
    };
    Some(eden_store::bootstrap_served_then_legacy(
        std::path::Path::new(&served),
        game_dat,
        |raw| explore_served(raw, Some(current)),
    ))
}

/// `raw` (a served container, as it holds each id) in the explore forms:
/// [`explore_provisioning`]'s head.
/// `current` (the archive) stands in for an old model's absent textures; `None`
/// serves the old models as converted.
pub(crate) fn explore_served(
    raw: std::sync::Arc<dyn AssetSource>,
    current: Option<std::sync::Arc<dyn AssetSource>>,
) -> std::sync::Arc<dyn AssetSource> {
    std::sync::Arc::new(ExploreServed { raw, current })
}

/// The explore container, each file in a form the readers take, or
/// `NotFound` so the chain falls through to the archive.
#[derive(Debug)]
struct ExploreServed {
    raw: std::sync::Arc<dyn AssetSource>,
    current: Option<std::sync::Arc<dyn AssetSource>>,
}

/// A served file as the explore chain hands it on: a texture expanded, an
/// old model converted, a model that will not expand refused (`None`).
fn explore_form(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.starts_with(b"ATEX") {
        return eden_assets::texture::bloat::bloat_atex(bytes).ok();
    }
    if bytes.starts_with(b"ATTX") {
        let tile = eden_assets::texture::attx_bloat::bloat_attx(bytes);
        return Some(tile.unwrap_or_else(|| bytes.to_vec()));
    }
    let is_model = eden_assets::map::MapChunks::parse(bytes)
        .is_ok_and(|c| EXPLORE_MODEL_TYPES.contains(&c.container_type));
    if !is_model {
        return Some(bytes.to_vec());
    }
    let model =
        eden_assets::model::explore::upgrade_old_model(bytes).unwrap_or_else(|| bytes.to_vec());
    let expanded = eden_assets::model::bloat::bloat_model(&model).ok()?;
    let expands = eden_assets::map::MapChunks::parse(&expanded)
        .is_ok_and(|c| c.iter().any(|k| k.id.raw() == EXPLORE_GEOMETRY));
    expands.then_some(model)
}

/// The `ffna` types of a model, and the expanded geometry chunk's id.
const EXPLORE_MODEL_TYPES: [u8; 2] = [2, 5];
const EXPLORE_GEOMETRY: u32 = 0x0FA0;
/// A served model's texture table (`0x0BBB`, a `u32` version, then the
/// `0x0FA5` table the bloat strips it to).
const EXPLORE_TEXTURE_TABLE: u32 = 0x0BBB;
const EXPLORE_TABLE_VERSION_LEN: usize = 4;
const EXPLORE_EXPANDED_TEXTURE_TABLE: u32 = 0x0FA5;

impl ExploreServed {
    /// `model` (a served old model) with every texture entry that neither the old container nor
    /// `current` holds replaced by the current revision's entry at the same index. Assumed: the
    /// index pairs the slots. With tables of different lengths, or no current revision, the OLD
    /// model is returned unchanged; its absent textures do not resolve and those parts take the
    /// caller's untextured fallback (a map prop's flat colour), as an old map's absent tile reads
    /// grey. A non-model, or an old model whose textures all resolve, is returned unchanged too.
    async fn current_textures(&self, id: AssetId, model: Vec<u8>) -> Option<Vec<u8>> {
        let Some(current) = &self.current else {
            return Some(model);
        };
        let absent = |entry: &TextureRef<'_>| {
            entry.file_id().is_some_and(|file| {
                let file = AssetId::from_raw(u64::from(file.get()));
                self.raw.probe(file) != Presence::Present
                    && current.probe(file) != Presence::Present
            })
        };
        let names_absent = served_texture_table(&model)
            .is_some_and(|(_, table)| table.entries().iter().any(absent));
        if !names_absent {
            return Some(model);
        }
        let old_len = served_texture_table(&model)?.1.len();
        let served = current.fetch(FetchRequest::one_off(id)).await.ok();
        let Some(new_table) = served
            .as_ref()
            .and_then(|s| current_texture_table(&s.bytes))
            .filter(|t| t.len() == old_len)
        else {
            // No index pairs the slots: the old model as it is.
            return Some(model);
        };
        let (old, old_table) = served_texture_table(&model)?;
        let mut table = old.get(..EXPLORE_TABLE_VERSION_LEN)?.to_vec();
        table.extend_from_slice(&u32::try_from(old_table.len()).ok()?.to_le_bytes());
        for (old, new) in old_table.entries().iter().zip(new_table.entries()) {
            let entry = if absent(old) { new } else { old };
            table.extend_from_slice(entry.code_units());
            table.extend_from_slice(&[0, 0]);
        }
        let chunks = eden_assets::map::MapChunks::parse(&model).ok()?;
        let out: Vec<_> = chunks
            .iter()
            .map(|c| {
                let bytes = if c.id.raw() == EXPLORE_TEXTURE_TABLE {
                    table.as_slice()
                } else {
                    c.bytes
                };
                (c.id, bytes)
            })
            .collect();
        eden_assets::map::write_container(chunks.container_type, &out).ok()
    }
}

/// The current revision's texture table: the archive serves a model expanded (`0x0FA5`, the table
/// without its version word), a container served (`0x0BBB`); both are read.
fn current_texture_table(bytes: &[u8]) -> Option<TextureTable<'_>> {
    if let Some((_, table)) = served_texture_table(bytes) {
        return Some(table);
    }
    let chunks = eden_assets::map::MapChunks::parse(bytes).ok()?;
    let chunk = chunks
        .iter()
        .find(|c| c.id.raw() == EXPLORE_EXPANDED_TEXTURE_TABLE)?
        .bytes;
    TextureTable::parse(chunk).ok()
}

/// A served model's texture-table chunk and the table in it; `None` for
/// anything else.
fn served_texture_table(bytes: &[u8]) -> Option<(&[u8], TextureTable<'_>)> {
    let chunks = eden_assets::map::MapChunks::parse(bytes).ok()?;
    if !EXPLORE_MODEL_TYPES.contains(&chunks.container_type) {
        return None;
    }
    let chunk = chunks
        .iter()
        .find(|c| c.id.raw() == EXPLORE_TEXTURE_TABLE)?
        .bytes;
    let table = TextureTable::parse(chunk.get(EXPLORE_TABLE_VERSION_LEN..)?).ok()?;
    Some((chunk, table))
}

impl AssetSource for ExploreServed {
    fn name(&self) -> &'static str {
        "explore-served"
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        Box::pin(async move {
            let id = req.id;
            let mut asset = self.raw.fetch(req).await?;
            let not_found = StoreError::NotFound {
                id,
                origin: "explore-served",
            };
            let Some(form) = explore_form(&asset.bytes) else {
                return Err(not_found);
            };
            let form = self.current_textures(id, form).await.ok_or(not_found)?;
            asset.bytes = form.into();
            Ok(asset)
        })
    }

    fn probe(&self, id: AssetId) -> Presence {
        self.raw.probe(id)
    }

    /// Unused: [`eden_store::bootstrap_served_then_legacy`]'s chain fetches
    /// many through [`AssetSource::fetch`].
    fn fetch_many(
        &self,
        _ids: Vec<AssetId>,
        _out: std::sync::mpsc::SyncSender<Completion>,
    ) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use eden_store::{Provenance, Verification};

    use super::*;

    /// Counts fetches; serves the id's low byte as the payload.
    #[derive(Debug, Default)]
    struct Counting(AtomicUsize);

    impl AssetSource for Counting {
        fn name(&self) -> &'static str {
            "counting"
        }

        fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Box::pin(async move {
                Ok(Asset {
                    id: req.id,
                    bytes: Arc::from(req.id.raw().to_le_bytes().as_slice()),
                    provenance: Provenance::Fixture,
                    verification: Verification::Unchecked,
                })
            })
        }

        fn probe(&self, _: AssetId) -> Presence {
            Presence::Unknown
        }

        fn fetch_many(
            &self,
            _: Vec<AssetId>,
            _: std::sync::mpsc::SyncSender<Completion>,
        ) -> BoxFuture<'_, ()> {
            Box::pin(async {})
        }
    }

    /// The map id is fetched once; other ids every time; a new map replaces
    /// the held one.
    #[test]
    fn the_map_file_is_fetched_once() {
        let inner = Counting::default();
        let memo = MapFileMemo::default();
        let source = memo.source(&inner, 7);
        for _ in 0..3 {
            let bytes = crate::geometry::fetch(&source, 7).expect("served");
            assert_eq!(bytes.first(), Some(&7));
            let _ = crate::geometry::fetch(&source, 8).expect("served");
        }
        assert_eq!(inner.0.load(Ordering::Relaxed), 4, "7 once, 8 three times");
        let other = memo.source(&inner, 9);
        let bytes = crate::geometry::fetch(&other, 9).expect("served");
        assert_eq!(bytes.first(), Some(&9));
        let _ = crate::geometry::fetch(&memo.source(&inner, 7), 7).expect("served");
        assert_eq!(inner.0.load(Ordering::Relaxed), 6, "9 replaced 7");
    }

    /// Serves fixed bytes per id; any other id is absent.
    #[derive(Debug, Default)]
    struct Files(std::collections::BTreeMap<u32, Vec<u8>>);

    impl AssetSource for Files {
        fn name(&self) -> &'static str {
            "files"
        }

        fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
            let bytes = u32::try_from(req.id.raw())
                .ok()
                .and_then(|id| self.0.get(&id).cloned());
            Box::pin(async move {
                let bytes = bytes.ok_or(StoreError::NotFound {
                    id: req.id,
                    origin: "files",
                })?;
                Ok(Asset {
                    id: req.id,
                    bytes: bytes.into(),
                    provenance: Provenance::Fixture,
                    verification: Verification::Unchecked,
                })
            })
        }

        fn probe(&self, id: AssetId) -> Presence {
            let held = u32::try_from(id.raw()).is_ok_and(|id| self.0.contains_key(&id));
            if held {
                Presence::Present
            } else {
                Presence::Absent
            }
        }

        fn fetch_many(
            &self,
            _: Vec<AssetId>,
            _: std::sync::mpsc::SyncSender<Completion>,
        ) -> BoxFuture<'_, ()> {
            Box::pin(async {})
        }
    }

    /// A served model (`ffna` type 2) whose `0x0BBB` names `textures`.
    #[allow(
        clippy::arithmetic_side_effects,
        clippy::integer_division,
        reason = "the id encoding on small fixture ids"
    )]
    fn model_naming(textures: &[u32]) -> Vec<u8> {
        let mut table = 1u32.to_le_bytes().to_vec();
        table.extend_from_slice(&u32::try_from(textures.len()).expect("few").to_le_bytes());
        for id in textures {
            let (n1, n0) = ((id - 1) / 0xff00 + 0x100, (id - 1) % 0xff00 + 0x100);
            for unit in [n0, n1, 0] {
                table.extend_from_slice(&u16::try_from(unit).expect("a unit").to_le_bytes());
            }
        }
        let chunks = [
            (
                eden_assets::map::ChunkId::from_raw(0x0BB8),
                [7u8; 3].as_slice(),
            ),
            (
                eden_assets::map::ChunkId::from_raw(EXPLORE_TEXTURE_TABLE),
                &table,
            ),
        ];
        eden_assets::map::write_container(2, &chunks).expect("a container")
    }

    /// An old model's texture that neither source holds takes the
    /// current revision's entry at its index; one the old container holds
    /// stays; with tables of two lengths the old model is kept as it is;
    /// a model naming nothing absent is kept.
    #[test]
    fn an_absent_old_texture_takes_the_current_entry_at_its_index() {
        const MODEL: u32 = 500;
        let (gone, kept, now) = (11_073, 11_064, 80_000);
        let mut raw = Files::default();
        raw.0.insert(kept, vec![1]);
        let mut current = Files::default();
        current.0.insert(MODEL, model_naming(&[now, 70_000]));
        current.0.insert(now, vec![1]);
        let served = ExploreServed {
            raw: Arc::new(raw),
            current: Some(Arc::new(current)),
        };
        let id = AssetId::from_raw(u64::from(MODEL));
        let fixed = eden_store::block_on(served.current_textures(id, model_naming(&[gone, kept])));
        assert_eq!(fixed, Some(model_naming(&[now, kept])));

        let longer = model_naming(&[gone, kept, kept]);
        let kept_old = eden_store::block_on(served.current_textures(id, longer.clone()));
        assert_eq!(kept_old, Some(longer));

        let resolved = model_naming(&[kept]);
        let same = eden_store::block_on(served.current_textures(id, resolved.clone()));
        assert_eq!(same, Some(resolved));
    }

    /// **The archive serves the current model expanded (`0x0FA5`, no version
    /// word), and its entries still stand in for the absent old ones.** Fails
    /// reading `0x0BBB` alone.
    #[test]
    fn the_current_entry_comes_from_an_expanded_table() {
        const MODEL: u32 = 500;
        let (gone, kept, now) = (11_073, 11_064, 80_000);
        let mut raw = Files::default();
        raw.0.insert(kept, vec![1]);
        let served_form = model_naming(&[now, 70_000]);
        let table = served_texture_table(&served_form).expect("a table").0;
        let expanded = eden_assets::map::write_container(
            2,
            &[(
                eden_assets::map::ChunkId::from_raw(EXPLORE_EXPANDED_TEXTURE_TABLE),
                table
                    .get(EXPLORE_TABLE_VERSION_LEN..)
                    .expect("the version word"),
            )],
        )
        .expect("a container");
        let mut current = Files::default();
        current.0.insert(MODEL, expanded);
        current.0.insert(now, vec![1]);
        let served = ExploreServed {
            raw: Arc::new(raw),
            current: Some(Arc::new(current)),
        };
        let id = AssetId::from_raw(u64::from(MODEL));
        let fixed = eden_store::block_on(served.current_textures(id, model_naming(&[gone, kept])));
        assert_eq!(fixed, Some(model_naming(&[now, kept])));
    }
}
