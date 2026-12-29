//! Where the file service lives: twelve hosts, one port.
//!
//! Headquarter loops to ten and GWToolbox to twelve; the client takes indices up to `0xb`,
//! so there are twelve.

/// The file service's TCP port.
///
/// The client reads the profile's `File` / `ClientPort` value: the default is `0x17e0` = 6112,
/// and the profile can override it.
pub const FILE_SERVER_PORT: u16 = 6112;

/// How many file servers the client knows about.
pub const FILE_SERVER_COUNT: u32 = 12;

/// The host name for one file server, `index` counting from zero.
///
/// Assumed: no environment or territory infix around the number. The 1-based
/// numbering follows both reference projects' `File1`-based names. If a live
/// connection ever fails to resolve, this is the first thing to doubt.
///
/// Returns `None` for `index >= FILE_SERVER_COUNT`, rather than wrapping or
/// clamping.
#[must_use]
pub fn file_server_host(index: u32) -> Option<String> {
    if index >= FILE_SERVER_COUNT {
        return None;
    }
    Some(format!("File{}.ArenaNetworks.com", index.saturating_add(1)))
}

/// All twelve host names, in numeric order.
///
/// Retail shuffles them with its own generator before looking them up and rate-limits
/// the whole lookup to once per 30000 ms. Eden does neither here: the
/// shuffle is load-spreading policy that belongs to whatever drives
/// reconnection, and a deterministic list is what a test can assert on.
#[must_use]
pub fn file_server_hosts() -> Vec<String> {
    (0..FILE_SERVER_COUNT)
        .filter_map(file_server_host)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{FILE_SERVER_COUNT, file_server_host, file_server_hosts};

    #[test]
    fn the_host_family_is_file1_through_file12() {
        assert_eq!(
            file_server_host(0).as_deref(),
            Some("File1.ArenaNetworks.com")
        );
        assert_eq!(
            file_server_host(11).as_deref(),
            Some("File12.ArenaNetworks.com")
        );
        // The client takes indices up to `0xb`; Eden returns `None` rather than
        // inventing a thirteenth host.
        assert_eq!(file_server_host(FILE_SERVER_COUNT), None);
        assert_eq!(file_server_hosts().len(), 12);
    }
}
