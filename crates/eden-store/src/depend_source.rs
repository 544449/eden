//! Reads Eden's container **by baseId**, the way the game's archive reads.
//!
//! # Why a container needs this and the archive does not
//!
//! Every id a caller asks for is a **baseId** (13290 is the composite table).
//! The file service is asked for a **fileId**, found in the dependency table
//! by baseId: one lookup, no chaining. The game's archive keeps what arrives
//! **under the baseId**: it hard-links such a baseId to its fileId's MFT slot.
//! **So the archive, read by baseId, is already converted**, and
//! [`crate::LegacyArchiveSource`] must not convert again.
//!
//! `-image` stores each id it fetched **under the id it fetched**. For 13290
//! the container therefore holds two records: 13290 itself (the service's
//! 2,300-byte pre-conversion original) and 375811 (the 105,531 bytes the archive
//! serves as 13290). Read by baseId without conversion, every card fails to
//! parse its composite table. This source is the conversion, on the container
//! arm only.
//!
//! # Identity for an id with no record
//!
//! Eden reads an id with no record in the table **as itself**; that is Eden's
//! own choice (`DependConvertingSource::convert`).
//!
//! # Where the table id comes from
//!
//! The file server announces the table id, and nothing in the container marks
//! which asset is the table. So `-image` records the id it was announced
//! ([`crate::provisioning_record`]) and the chain passes it here from that record. A missing,
//! unreadable or malformed table is a setup error ([`crate::StoreError::DependTable`]), never a
//! silent identity map: that identity map is exactly the 2,300-byte 13290 reaching every card.
//!
//! # Integrity
//!
//! The container verifies the record it read, under the id it read
//! (375811), before this source sees the bytes; the requested id (13290) is
//! written onto the [`Asset`] afterwards, deliberately, and the read id is
//! carried in [`Provenance::LocalContainer`]'s `read_as`.

use std::sync::Arc;
use std::sync::mpsc::SyncSender;

use eden_container::Container;
use eden_core::AssetId;

use crate::asset::{Asset, Completion, FetchRequest, Presence, Provenance};
use crate::error::StoreError;
use crate::source::{AssetSource, BoxFuture, fetch_all_concurrently};

/// This source's name in diagnostics and errors.
const NAME: &str = "local-container-by-base-id";

/// The container arm, read by baseId through a dependency table.
#[derive(Debug)]
pub struct DependConvertingSource {
    inner: Arc<dyn AssetSource>,
    /// `(baseId, fileId)` for every record where the two differ, sorted by
    /// baseId ([`crate::depend::conversions`]).
    conversions: Vec<(u32, u32)>,
}

impl DependConvertingSource {
    /// Reads dependency table `table` out of `container` and wraps `inner`,
    /// the container's own source, with its conversions.
    ///
    /// The table is parsed once, here, with the bounded parser.
    ///
    /// # Errors
    ///
    /// [`StoreError::DependTable`] if `table` is not in the container, will
    /// not read, or will not parse.
    pub fn open(
        container: &Container,
        table: AssetId,
        inner: Arc<dyn AssetSource>,
    ) -> Result<Self, StoreError> {
        let bytes = container.read(table).map_err(|_| StoreError::DependTable {
            origin: NAME,
            table: Some(table),
            error: None,
        })?;
        Self::from_table(&bytes, table, inner)
    }

    /// Wraps `inner` with the conversions of dependency
    /// table `table` whose bytes are `bytes` (read from wherever the caller
    /// read them: the on-demand chain fetches it from the file service).
    ///
    /// # Errors
    ///
    /// [`StoreError::DependTable`] if `bytes` will not parse as a table.
    pub fn from_table(
        bytes: &[u8],
        table: AssetId,
        inner: Arc<dyn AssetSource>,
    ) -> Result<Self, StoreError> {
        let conversions =
            crate::depend::conversions(bytes).map_err(|error| StoreError::DependTable {
                origin: NAME,
                table: Some(table),
                error: Some(error),
            })?;
        tracing::info!(
            source = NAME,
            table = table.raw(),
            conversions = conversions.len(),
            "container reads convert baseId to fileId"
        );
        Ok(Self { inner, conversions })
    }

    /// How many baseIds read as another id.
    #[must_use]
    pub fn conversion_count(&self) -> usize {
        self.conversions.len()
    }

    /// The id the container is read under for requested `id`.
    fn convert(&self, id: AssetId) -> AssetId {
        let Ok(base) = u32::try_from(id.raw()) else {
            return id;
        };
        match self.conversions.binary_search_by_key(&base, |&(b, _)| b) {
            Ok(at) => self
                .conversions
                .get(at)
                .map_or(id, |&(_, file)| AssetId::from_raw(u64::from(file))),
            // No record: Eden reads it as itself. See the module docs.
            Err(_) => id,
        }
    }
}

impl AssetSource for DependConvertingSource {
    fn name(&self) -> &'static str {
        NAME
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        let requested = req.id;
        let read = self.convert(requested);
        let fetch = self.inner.fetch(FetchRequest { id: read, ..req });
        Box::pin(async move {
            let mut asset = fetch.await.map_err(|error| match error {
                // "Not here" names the id the caller asked for, so a composite
                // falls through for the right one.
                StoreError::NotFound { origin, .. } => StoreError::NotFound {
                    id: requested,
                    origin,
                },
                other => other,
            })?;
            if read != requested {
                tracing::debug!(
                    requested = requested.raw(),
                    read = read.raw(),
                    "container read by baseId"
                );
                // After the container checked the record against `read`: the
                // caller asked for `requested`, and that is the asset it gets.
                asset.id = requested;
                if let Provenance::LocalContainer { read_as, .. } = &mut asset.provenance {
                    *read_as = Some(read);
                }
            }
            Ok(asset)
        })
    }

    fn probe(&self, id: AssetId) -> Presence {
        self.inner.probe(self.convert(id))
    }

    /// Every id through [`Self::fetch`], so a batch cannot bypass the
    /// conversion.
    fn fetch_many(&self, ids: Vec<AssetId>, out: SyncSender<Completion>) -> BoxFuture<'_, ()> {
        fetch_all_concurrently(self, ids, out)
    }
}
