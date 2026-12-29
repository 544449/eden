//! A read-only census of Eden's container: which file ids it holds, and each
//! one's bytes, for a caller that must enumerate (the map explorer's list on a
//! profile with no archive).
//!
//! **No read path enumerates**: a load asks for an id through
//! [`crate::AssetSource`]. This is the one place outside `eden-container` that
//! walks the index, and it is read-only: it never creates a container that is
//! not there, and never writes.

use std::path::Path;
use std::sync::Arc;

use eden_container::Container;
use eden_core::AssetId;

use crate::StoreError;

/// An open container, for a census.
#[derive(Debug)]
pub struct ContainerCensus {
    container: Arc<Container>,
}

impl ContainerCensus {
    /// Opens the container at `root`, resolved as every open is (`None`: the
    /// process's container, then the platform default). `None` when there is
    /// no container there.
    ///
    /// # Errors
    ///
    /// [`StoreError::Container`] when a container is there but will not open.
    pub fn open(root: Option<&Path>) -> Result<Option<Self>, StoreError> {
        let Ok(path) = eden_container::location::resolve(root) else {
            return Ok(None);
        };
        if !path.exists() {
            return Ok(None);
        }
        let container = Container::open(&path).map_err(|error| StoreError::Container {
            origin: "census",
            error,
        })?;
        Ok(Some(Self { container }))
    }

    /// Every live id that is a game file id (fits 32 bits), ascending.
    #[must_use]
    pub fn file_ids(&self) -> Vec<u32> {
        let mut ids: Vec<u32> = self
            .container
            .ids()
            .into_iter()
            .filter_map(|id| u32::try_from(id.raw()).ok())
            .collect();
        ids.sort_unstable();
        ids
    }

    /// The live records the index binds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.container.len()
    }

    /// Whether the container binds nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.container.is_empty()
    }

    /// The published index generation; it advances at every checkpoint.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.container.generation()
    }

    /// File `file_id`'s bytes, as a load reads them.
    ///
    /// # Errors
    ///
    /// [`StoreError::Container`]: not held, or the record will not read.
    pub fn read(&self, file_id: u32) -> Result<Vec<u8>, StoreError> {
        self.container
            .read(AssetId::from_raw(u64::from(file_id)))
            .map_err(|error| StoreError::Container {
                origin: "census",
                error,
            })
    }
}
