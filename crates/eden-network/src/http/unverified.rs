//! The one exception to certificate verification: TLS to a **custom portal**
//! whose certificate is not verified — self-signed, expired, another name, any.
//!
//! **This is the only file in the crate that names a certificate verifier**
//! (`super::tests::no_certificate_verification_escape_hatch_exists` scans
//! every other one and requires this one to exist). The limits, each
//! structural:
//!
//! 1. The no-verify configuration is built only by
//!    [`RustlsTransport::with_unverified_portal`](super::RustlsTransport::with_unverified_portal),
//!    which takes an [`UnverifiedPortal`]; that value has one constructor,
//!    from a [`HostOverride`] — the operator's configured host, whose own one
//!    constructor is the configuration parse. The retail path has no
//!    `HostOverride`, so it cannot make one: `RustlsTransport::new` alone
//!    verifies, as before.
//! 2. A request uses it only when its [`Origin`](super::Origin) was built
//!    with `Origin::unverified_portal` from the same value, and the
//!    transport checks the origin's host and port against the portal it was
//!    given before any socket opens. An origin to any other host, and every
//!    verified origin, goes through the verifying configuration.
//!    (`eden-portal` gives the account-site endpoint #6 the
//!    unverified origin too when a custom portal is configured, because #6
//!    then goes to that same host; retail's #6 stays verified.)
//! 3. The handshake's signature is still checked against the certificate
//!    presented: what is skipped is who signed the certificate, its dates
//!    and its name — not the proof that the peer holds its key.

use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};

use super::HostOverride;

/// The custom portal a transport may reach over TLS without verifying its
/// certificate: the operator's host ([`HostOverride`]) and port. One
/// constructor.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct UnverifiedPortal {
    host: String,
    port: u16,
}

impl UnverifiedPortal {
    /// The configured portal `host` on `port`.
    #[must_use]
    pub fn for_override(host: &HostOverride, port: u16) -> Self {
        Self {
            host: host.host().to_owned(),
            port,
        }
    }

    /// The host.
    #[must_use]
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The port.
    #[must_use]
    pub const fn port(&self) -> u16 {
        self.port
    }
}

/// Accepts any certificate; checks the handshake signature with `provider`'s
/// algorithms.
#[derive(Debug)]
struct AnyCertificate {
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for AnyCertificate {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// The no-verify client configuration, on the same provider and protocol
/// versions as the verifying one.
///
/// # Panics
///
/// As `RustlsTransport::new`: only if the provider rejects rustls's default
/// protocol versions.
pub(super) fn client_config() -> rustls::ClientConfig {
    let provider = Arc::new(super::provider::backend().tls());
    #[allow(
        clippy::expect_used,
        reason = "both providers support rustls's default versions; a failure is a pinned-crate defect"
    )]
    rustls::ClientConfig::builder_with_provider(Arc::clone(&provider))
        .with_safe_default_protocol_versions()
        .expect("the provider supports the default TLS versions")
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AnyCertificate { provider }))
        .with_no_client_auth()
}
