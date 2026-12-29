//! The composition root's door to the network: the user's live-dial permit
//! and the one TCP transport the auth and game links share.
//!
//! `eden-cli` names `eden-link` and never `eden-network`, so the permit
//! `eden_network::transport::dial` defines reaches the
//! root through here. Nothing is added: the permit is re-exported, not
//! wrapped. **The re-export carries the constructor too** — crate edges do
//! not restrict minting; the constructor's runtime gate does (the process said
//! it is the client, and its run selected live). And
//! the live-dial check requires the one call of
//! `LiveDial::from_selection` to be in `eden-cli`, which is why this
//! module deliberately offers no minting wrapper: a wrapper here would be the
//! second site.
//!
//! **No unsanctioned dial.** A transport from [`tcp_transport`] with `None` dials
//! loopback only, before any name resolution. `Some(&permit)` exists
//! for a live run and nothing else.

use std::sync::Arc;

pub use eden_network::NetworkError;
pub use eden_network::auth::{AUTH_SERVER_HOST, AUTH_SERVER_PORT, auth_server_address};
pub use eden_network::transport::dial::{
    DialRefusal, LauncherPick, LiveDial, LiveSelection, is_loopback_host,
};
pub use eden_network::transport::stream::{ByteStream, StreamRead};
pub use eden_network::transport::{FileTransport, NetAddress};

use eden_network::transport::tcp::TcpTransport;

/// The TCP transport for the auth and game links (and the file service),
/// bound to the runtime the caller is **inside** — call it within the
/// root's `Runtime::enter()` or `block_on`.
///
/// `None`: loopback only. `Some(permit)`: any host, for the user's live run.
/// Sockets get retail's options either way (`SO_SNDBUF`/`SO_RCVBUF` 0xffff,
/// abortive close, ordered `TCP_NODELAY`).
///
/// # Errors
///
/// `NetworkError::NotConnected { id: 0 }` when there is no current runtime —
/// a wiring fault in the root, not a network failure.
pub fn tcp_transport(permit: Option<&LiveDial>) -> Result<Arc<dyn FileTransport>, NetworkError> {
    let transport = TcpTransport::on_current_runtime()?;
    let transport = match permit {
        Some(permit) => transport.with_live_dial(permit),
        None => transport,
    };
    Ok(Arc::new(transport))
}

#[cfg(test)]
mod tests {
    use super::{LauncherPick, LiveDial, LiveSelection, tcp_transport};

    /// A test process cannot mint a permit through this door either: it
    /// never says it is the client. (Test code; the live-dial check does not count it.)
    #[test]
    fn a_test_cannot_mint_the_permit_through_eden_link() {
        for selection in [
            LiveSelection::LiveFlow,
            LiveSelection::Image,
            LiveSelection::Launcher(LauncherPick::from_launcher_window()),
        ] {
            assert!(LiveDial::from_selection(selection).is_err());
        }
    }

    /// eden-link names no runtime; outside one, the constructor is a wiring
    /// error and opens nothing. The dial refusal itself is tested where the
    /// policy lives (`eden_network::transport::{dial, tcp}`), offline.
    #[test]
    fn outside_a_runtime_the_transport_is_a_wiring_error() {
        assert!(tcp_transport(None).is_err());
    }
}
