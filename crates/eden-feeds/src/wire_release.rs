//! Giving coded strings back to the string service.

use eden_client::ui_strings::{StringService, WireHandle};

/// Releases every one of `handles`.
pub fn release_all(service: &mut StringService, handles: impl IntoIterator<Item = WireHandle>) {
    for handle in handles {
        service.release(handle);
    }
}
