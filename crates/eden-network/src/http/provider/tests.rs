use std::io::{Read, Write};
use std::sync::Arc;

use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
use rustls::{ClientConnection, ServerConnection, SupportedProtocolVersion};

use super::Backend;
use crate::digest::sha256_with;

/// Test-only, made for this test with openssl: a CA and a
/// P-256 leaf for `handshake.invalid` it signed. Trusted nowhere else.
const TEST_CA: &[u8] = include_bytes!("test-ca.der");
const TEST_LEAF: &[u8] = include_bytes!("test-leaf.der");
const TEST_LEAF_KEY: &[u8] = include_bytes!("test-leaf-key.der");

/// The pick follows graviola's own CPU answer: graviola where it runs,
/// ring where it does not. Fails when `for_cpu` ignores its argument.
#[test]
fn the_pick_follows_graviolas_own_cpu_answer() {
    assert_eq!(Backend::for_cpu(true), Backend::Graviola);
    assert_eq!(Backend::for_cpu(false), Backend::Ring);
    assert_eq!(
        super::backend(),
        Backend::for_cpu(graviola::util::is_cpu_supported())
    );
}

/// The fallback's SHA-256 is graviola's, on FIPS 180-2's vectors and a
/// multi-block input. Fails when the fallback hashes one byte less.
#[test]
fn the_fallback_sha256_equals_graviolas() {
    let long: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
    let vectors: [(&[u8], Option<&str>); 3] = [
        (
            b"",
            Some("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
        ),
        (
            b"abc",
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
        ),
        (&long, None),
    ];
    let graviola = graviola::util::is_cpu_supported();
    for (input, known) in vectors {
        let fallback = sha256_with(Backend::Ring, input);
        if let Some(known) = known {
            use std::fmt::Write as _;
            let hex = fallback.iter().fold(String::new(), |mut hex, b| {
                write!(hex, "{b:02x}").unwrap();
                hex
            });
            assert_eq!(hex, known);
        }
        // graviola only where it runs (this test must pass on the old CPU).
        if graviola {
            assert_eq!(fallback, sha256_with(Backend::Graviola, input));
        }
    }
}

/// Drives a client and a server connection in memory (no socket, no
/// host) until both finish the handshake, then a message each way.
fn handshake(
    client_backend: Backend,
    server_backend: Backend,
    version: &'static SupportedProtocolVersion,
) {
    let mut roots = rustls::RootCertStore::empty();
    roots
        .add(CertificateDer::from(TEST_CA.to_vec()))
        .expect("the test CA");
    let client = rustls::ClientConfig::builder_with_provider(Arc::new(client_backend.tls()))
        .with_protocol_versions(&[version])
        .expect("the version")
        .with_root_certificates(roots)
        .with_no_client_auth();
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(TEST_LEAF_KEY.to_vec()));
    let server = rustls::ServerConfig::builder_with_provider(Arc::new(server_backend.tls()))
        .with_protocol_versions(&[version])
        .expect("the version")
        .with_no_client_auth()
        .with_single_cert(vec![CertificateDer::from(TEST_LEAF.to_vec())], key)
        .expect("the test leaf");
    let name = ServerName::try_from("handshake.invalid").expect("a name");
    let mut client = ClientConnection::new(Arc::new(client), name).expect("client");
    let mut server = ServerConnection::new(Arc::new(server)).expect("server");
    client.writer().write_all(b"ping").expect("queued");
    let mut got = Vec::new();
    for _ in 0..16 {
        let mut wire = Vec::new();
        client.write_tls(&mut wire).expect("client out");
        server.read_tls(&mut wire.as_slice()).expect("server in");
        server.process_new_packets().expect("the server accepts");
        let mut wire = Vec::new();
        server.write_tls(&mut wire).expect("server out");
        client.read_tls(&mut wire.as_slice()).expect("client in");
        client.process_new_packets().expect("the client accepts");
        let _ = server.reader().read_to_end(&mut got);
        if !client.is_handshaking() && !server.is_handshaking() && got == b"ping" {
            break;
        }
    }
    assert!(!client.is_handshaking(), "{version:?}");
    assert_eq!(got, b"ping", "{version:?}");
    assert_eq!(client.protocol_version(), Some(version.version));
}

/// The fallback (ring) completes TLS 1.3 and 1.2 handshakes (rustls's
/// own protocol code, certificate checks by its webpki) against an
/// in-process rustls server, the fallback's and graviola's where it runs.
/// Fails when the fallback has no key-exchange groups.
#[test]
fn the_fallback_completes_a_handshake() {
    let mut servers = vec![Backend::Ring];
    if graviola::util::is_cpu_supported() {
        servers.push(Backend::Graviola);
    }
    for server in servers {
        for version in [&rustls::version::TLS13, &rustls::version::TLS12] {
            handshake(Backend::Ring, server, version);
        }
    }
}
