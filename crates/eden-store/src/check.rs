//! Every stored file of a container read back ([`check_container`]).

use std::path::Path;

use eden_container::Container;

use crate::error::StoreError;

/// Opens the container at `root` and reads every file it holds
/// ([`Container::check`]), without its writer and without a connection.
///
/// # Errors
///
/// [`StoreError::Container`] when the container does not open. A file that
/// does not read is in the report.
pub fn check_container(
    root: &Path,
    threads: usize,
    progress: &(dyn Fn(u64, u64) + Sync),
    stop: &(dyn Fn() -> bool + Sync),
) -> Result<eden_container::CheckReport, StoreError> {
    let container = Container::open(root).map_err(|error| StoreError::Container {
        origin: "check",
        error,
    })?;
    Ok(container.check(threads, progress, stop))
}
