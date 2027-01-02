//! A retail archive with another source behind it, for the files it lacks.
//!
//! The archive answers for every file its directory names, whatever that
//! answer is: a file that will not read, or keeps no such stream, is not
//! asked of the source behind it. Only a file the directory does not name is.

use std::sync::Arc;
use std::sync::mpsc::SyncSender;

use eden_core::AssetId;

use crate::asset::{Asset, Completion, FetchRequest, Presence};
use crate::error::StoreError;
use crate::source::{AssetSource, BoxFuture, fetch_all_concurrently};

/// `archive`, then `behind` for a file `archive` does not name (module docs).
#[derive(Debug)]
pub(crate) struct BehindArchive {
    pub(crate) archive: Arc<dyn AssetSource>,
    pub(crate) behind: Arc<dyn AssetSource>,
}

impl BehindArchive {
    fn holder(&self, id: AssetId) -> &dyn AssetSource {
        if self.archive.probe(id) == Presence::Absent {
            self.behind.as_ref()
        } else {
            self.archive.as_ref()
        }
    }
}

impl AssetSource for BehindArchive {
    fn name(&self) -> &'static str {
        "archive-then-service"
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        self.holder(req.id).fetch(req)
    }

    fn fetch_stream(&self, id: AssetId, stream: u16) -> BoxFuture<'_, Result<Asset, StoreError>> {
        self.holder(id).fetch_stream(id, stream)
    }

    fn probe(&self, id: AssetId) -> Presence {
        self.holder(id).probe(id)
    }

    fn fetch_many(&self, ids: Vec<AssetId>, out: SyncSender<Completion>) -> BoxFuture<'_, ()> {
        fetch_all_concurrently(self, ids, out)
    }
}
