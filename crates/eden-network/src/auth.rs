//! Where the account link connects: the auth server, port 6112.
//!
//! The account link's protocol — the handshake frames, the cipher, the
//! message codec — lives in `eden-account`, and its one engine is
//! `eden-client`'s `Session`, which drives this crate's
//! [`ByteStream`](crate::transport::stream::ByteStream). What is left for this
//! crate is the part that is about *where* rather than *what*: the endpoint,
//! which a composition root hands to the transport.
//!
//! These are constants, not a client; no test resolves them.
//!
//! The client's default port is 6112, overridable by `-authsrv host:port`.
//!
//! # What retail does that this does not
//!
//! - **Resolution and choice.** Retail resolves the host into a list, prefers
//!   a sticky last-good address, and otherwise
//!   takes one at random. `NetAddress` carries a name and leaves resolution to
//!   the transport, which connects to whatever the OS resolver returns first.
//! - **The data-centre id.** Index 1 of the domain table is `NCPlatform.net`,
//!   selected through `geodc.arenanetworks.com`; index 0 is the normal case
//!   and the only one here.

use crate::transport::NetAddress;

/// The auth server's hostname — the composed hostname for data center 0.
pub const AUTH_SERVER_HOST: &str = "Auth1.ArenaNetworks.com";

/// The default port, `0x17e0`.
pub const AUTH_SERVER_PORT: u16 = 6112;

/// The live auth server's address, for the composition root.
///
/// Every test in the tree uses a loopback address instead.
#[must_use]
pub fn auth_server_address() -> NetAddress {
    NetAddress::new(AUTH_SERVER_HOST.to_owned(), AUTH_SERVER_PORT)
}

#[cfg(test)]
mod tests {
    use super::{AUTH_SERVER_HOST, AUTH_SERVER_PORT, auth_server_address};

    /// The port read big-endian out of `AtoC 9` is the same 6112, and
    /// `0x17e0` is the client's default. Nothing here connects.
    #[test]
    fn the_endpoint_is_the_expected_host_and_port() {
        assert_eq!(AUTH_SERVER_PORT, 0x17e0);
        assert_eq!(AUTH_SERVER_HOST, "Auth1.ArenaNetworks.com");
        assert_eq!(
            auth_server_address().to_string(),
            "Auth1.ArenaNetworks.com:6112"
        );
    }
}
