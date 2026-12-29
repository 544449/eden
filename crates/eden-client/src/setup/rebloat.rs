//! A container filled before maps were stored bloated holds each map in its
//! stage-1 download form, which the map readers do not parse. [`rebloat_maps`]
//! stores every such map again in the stage-2 form the write path stores
//! ([`ServiceForm`]), offline: the models and the executable its bloat reads
//! come from the same container, and its dependency table and executable are
//! the ones the container's provisioning record names.

use std::sync::Arc;

use eden_core::AssetId;
use eden_store::{AssetSource, AssetStore, FetchRequest, StoredFormOf, block_on};

use crate::setup::download::ServiceForm;

/// What [`rebloat_maps`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct RebloatCounts {
    /// Maps found in the download form.
    pub maps: usize,
    /// Of those, stored again in the stage-2 form.
    pub rebloated: usize,
    /// Of those, left as they were, and why.
    pub failed: Vec<(AssetId, String)>,
    /// Ids that would not read.
    pub unread: usize,
}

/// Whether `bytes` are a map in its stage-1 download form.
fn is_download_form_map(bytes: &[u8]) -> bool {
    use eden_assets::map::bloat::{MAP_CONTAINER_TYPE, STRIP_STAGE};
    eden_assets::map::MapChunks::parse(bytes).is_ok_and(|chunks| {
        chunks.container_type == MAP_CONTAINER_TYPE
            && chunks.iter().any(|chunk| chunk.id.stage == STRIP_STAGE)
    })
}

/// Stores every map among `ids` that `source` holds in its download form
/// again into `store`, bloated as [`ServiceForm`] bloats a served map.
/// `source` serves the bloat's models, its zone-scatter executable and the
/// provisioning record (without one, models are read by their baseId).
/// `on_map` hears each map: `None` stored, `Some(reason)` left as it was.
pub fn rebloat_maps(
    ids: &[AssetId],
    source: &dyn AssetSource,
    store: &dyn AssetStore,
    on_map: &mut dyn FnMut(AssetId, Option<&str>),
) -> RebloatCounts {
    let form = ServiceForm::default();
    let record = block_on(source.fetch(FetchRequest::one_off(eden_store::PROVISIONING_RECORD_ID)))
        .ok()
        .and_then(|asset| eden_store::ProvisioningRecord::parse(&asset.bytes).ok());
    if let Some(record) = record {
        form.announced(record.depend_table, record.latest_exe);
    }
    let mut counts = RebloatCounts::default();
    for &id in ids {
        let Ok(served) = block_on(source.fetch(FetchRequest::one_off(id))) else {
            counts.unread = counts.unread.saturating_add(1);
            continue;
        };
        if !is_download_form_map(&served.bytes) {
            continue;
        }
        counts.maps = counts.maps.saturating_add(1);
        let outcome = match form.stored(id, &served.bytes, source) {
            Ok(Some(bloated)) => {
                let put = block_on(store.put(id, Arc::from(bloated)));
                put.map_err(|error| format!("store: {error}"))
            }
            Ok(None) => Err("the bloat stored nothing".to_owned()),
            Err(error) => Err(error),
        };
        match outcome {
            Ok(()) => {
                counts.rebloated = counts.rebloated.saturating_add(1);
                on_map(id, None);
            }
            Err(reason) => {
                on_map(id, Some(&reason));
                counts.failed.push((id, reason));
            }
        }
    }
    counts
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    use eden_assets::map::bloat::{BLOAT_STAGE, MAP_CONTAINER_TYPE, STRIP_STAGE};
    use eden_assets::map::{ChunkId, ChunkTag, MapChunks, write_container};
    use eden_store::{
        Asset, BoxFuture, Completion, Presence, Provenance, StoreError, Verification,
    };

    use super::*;

    /// Fixed bytes per id; any other id is absent.
    #[derive(Debug, Default)]
    struct Files(BTreeMap<u64, Vec<u8>>);

    impl AssetSource for Files {
        fn name(&self) -> &'static str {
            "files"
        }

        fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
            let bytes = self.0.get(&req.id.raw()).cloned();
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

    /// Records every put.
    #[derive(Debug, Default)]
    struct Puts(Mutex<BTreeMap<u64, Vec<u8>>>);

    impl AssetStore for Puts {
        fn name(&self) -> &'static str {
            "puts"
        }

        fn put(&self, id: AssetId, bytes: Arc<[u8]>) -> BoxFuture<'_, Result<(), StoreError>> {
            self.0
                .lock()
                .expect("puts")
                .insert(id.raw(), bytes.to_vec());
            Box::pin(async { Ok(()) })
        }
    }

    /// A map of one water chunk at `stage`.
    fn map_at(stage: u8) -> Vec<u8> {
        let id = ChunkId {
            base: ChunkTag::Water,
            variant: 0,
            stage,
        };
        write_container(MAP_CONTAINER_TYPE, &[(id, &[1_u8, 2, 3][..])]).expect("small")
    }

    /// **A download-form map is stored again at stage 2; a stage-2 map and a
    /// file that is not a map are left alone.**
    #[test]
    fn a_download_form_map_is_stored_again_bloated() {
        let mut files = Files::default();
        files.0.insert(7, map_at(STRIP_STAGE));
        files.0.insert(8, b"not a map".to_vec());
        files.0.insert(9, map_at(BLOAT_STAGE));
        let ids: Vec<AssetId> = [7, 8, 9, 10].map(AssetId::from_raw).to_vec();
        let puts = Puts::default();
        let mut heard = Vec::new();
        let counts = rebloat_maps(&ids, &files, &puts, &mut |id, failed| {
            heard.push((id.raw(), failed.map(str::to_owned)));
        });
        assert_eq!(
            counts,
            RebloatCounts {
                maps: 1,
                rebloated: 1,
                failed: Vec::new(),
                unread: 1,
            }
        );
        assert_eq!(heard, [(7, None)]);
        let puts = puts.0.into_inner().expect("puts");
        assert_eq!(puts.keys().copied().collect::<Vec<_>>(), [7]);
        let stages: Vec<u8> = MapChunks::parse(&puts[&7])
            .expect("a map")
            .iter()
            .map(|chunk| chunk.id.stage)
            .collect();
        assert!(
            !stages.is_empty() && stages.iter().all(|&s| s == BLOAT_STAGE),
            "{stages:?}"
        );
    }
}
