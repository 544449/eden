//! Where Leg A is composed: a working [`PortalClient`] from a [`HostConfig`],
//! with or without a transport supplied.
//!
//! # What this module is for
//!
//! `PortalClient::sign_in` lives in `impl<T: HttpTransport, C: Clock>`, and
//! `HttpTransport` is a name `eden-network` publishes. So constructing a live
//! client requires a crate that can name **both** it and [`PortalClient`], and
//! only this one can: `eden-client` has no `eden-network` edge, `eden-cli`'s
//! manifest is `eden-core` + `eden-client`, and `eden-portal` may not name an
//! HTTP or TLS crate. The property that shapes it:
//!
//! > The crate holding the plaintext password obtains a working login without
//! > gaining the ability to open, configure, or observe a socket.
//!
//! So no concrete transport type is named here. The constructors are
//! `eden_network::http::default_transport` and `live_transport`, and
//! [`bootstrap`] / [`bootstrap_live`] are thin wrappers over them. They take no
//! configuration: the build id (a fact about the game, sent as the
//! `User-Agent`, the same value the auth connect header carries, so the caller
//! supplies it) and, for [`bootstrap_live`] only, the user's permit. There is no
//! verifier setting, root store, proxy or header reachable from here.
//!
//! Neither `HttpTransport` nor `RustlsTransport` is re-exported: a caller writes
//! [`LivePortalClient`] and calls methods on it. [`PortalClient::new`] and
//! [`PortalClient::with_clock`] stay public for tests with their own transport.
//!
//! # No credential passes through this module
//!
//! Nothing here takes, holds, derives or renders one. [`HostConfig`] is two
//! host names and a port; the login name, the password and the OTP enter at
//! [`PortalClient::sign_in`] and [`PortalClient::submit_second_factor`], which
//! this module does not wrap.
//!
//! # What is tested
//!
//! Tests never dial out, so none calls [`bootstrap`] and then `sign_in`. They
//! drive the erased composition through `double::FakeTransport`, which covers
//! every failure path Leg A classifies; [`bootstrap`] is constructed and
//! stopped. [`bootstrap_live`] cannot be called by any test: its permit is
//! minted only from the user's own command line, which libtest rejects
//! (`eden_network::transport::dial`), so its test pins the signature. No file
//! of the game's is needed.

use std::sync::Arc;

use eden_network::http::{
    HttpTransport, default_transport, live_transport, live_transport_unverified,
};
use eden_network::transport::dial::LiveDial;

use crate::endpoint::HostConfig;
use crate::flow::PortalClient;

/// The assembled Leg A client, under `eden-portal`'s own name.
///
/// The type erasure is the point: a caller writes `eden_portal::` and never an
/// `eden_network::` path, which is `eden_store::Provisioning`'s trick with a
/// type alias instead of a wrapper struct — [`PortalClient`]'s API is already
/// the right one, and wrapping it would duplicate five methods for nothing.
///
/// It rests on `Arc<dyn HttpTransport>: HttpTransport`, which holds because
/// `eden-network` provides `impl<T: HttpTransport + ?Sized> HttpTransport for
/// Arc<T>` and the trait is object-safe (its supertraits are `Send + Sync +
/// Debug`, all present on the object).
pub type LivePortalClient = PortalClient<Arc<dyn HttpTransport>>;

/// Leg A over a supplied transport. **The primary form.**
///
/// This is the half that keeps login testable: an in-crate double
/// substitutes for the transport and the whole login sequence is exercised
/// with no socket, no bound port and no server. Every test below uses it.
#[must_use]
pub fn bootstrap_with_transport(
    transport: Arc<dyn HttpTransport>,
    hosts: HostConfig,
) -> LivePortalClient {
    PortalClient::new(transport, hosts)
}

/// Why [`bootstrap`] refused a host configuration.
///
/// Not a `PortalError`: nothing was requested, and no diagnostics code
/// exists for it. It is the configuration refusing to leave the machine.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[error("the portal host configuration is not loopback; a live dial needs the user's permit")]
pub struct LiveDialRequired;

/// Leg A over the transport `eden-network` builds when nothing is supplied —
/// **loopback only**.
///
/// The half that closes the gap: [`bootstrap_with_transport`] alone still
/// leaves the question *who constructs the argument*, and under every
/// alternative placement the answer is a crate that may not name one. That
/// makes this the single place above `eden-network` where a real transport
/// meets a host configuration, so it is where the dial policy sits: a
/// configuration that is not [`HostConfig::is_loopback`] — including
/// [`HostConfig::retail`] — is refused. A live dial is [`bootstrap_live`].
/// The transport enforces the same rule a second time, before resolving
/// (`eden_network::transport::dial::is_loopback_host`); a request that got
/// past this check would come back as `EDEN-5203`.
///
/// `build_id` is the same value the auth connect header sends (see the module
/// docs).
///
/// **No connection is attempted here.** `default_transport` does no IO and the
/// first request opens the first connection.
///
/// # Errors
///
/// [`LiveDialRequired`] for any configuration that could leave the machine.
pub fn bootstrap(hosts: HostConfig, build_id: u32) -> Result<LivePortalClient, LiveDialRequired> {
    if !hosts.is_loopback() {
        return Err(LiveDialRequired);
    }
    Ok(bootstrap_with_transport(default_transport(build_id), hosts))
}

/// Leg A for a live run: any host configuration, retail included,
/// over the transport `eden-network` builds with the user's permit lent.
///
/// The permit is borrowed and only ever reaches `live_transport`; it cannot
/// be minted anywhere but `eden-cli` on a run the user selected live
/// (`LiveDial::from_selection`).
/// `build_id` as for [`bootstrap`].
///
/// **No connection is attempted here** either; the first request opens the
/// first one.
#[must_use]
pub fn bootstrap_live(hosts: HostConfig, permit: &LiveDial, build_id: u32) -> LivePortalClient {
    // Only a configuration that names a custom TLS portal
    // gets the transport that may skip its certificate (and only its).
    let transport = match hosts.unverified_portal() {
        Some(portal) => live_transport_unverified(build_id, permit, &portal),
        None => live_transport(build_id, permit),
    };
    bootstrap_with_transport(transport, hosts)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use eden_core::error::Classify;
    use eden_network::http::{HttpTransport, NetworkError};

    use super::{
        LiveDial, LiveDialRequired, LivePortalClient, bootstrap, bootstrap_live,
        bootstrap_with_transport,
    };
    use crate::creds::{CreationFlags, LoginName, Password};
    use crate::double::{Answer, FakeClock, FakeTransport};
    use crate::endpoint::HostConfig;
    use crate::flow::Progress;

    // --- sentinels -------------------------------
    //
    // Hand-authored shapes carrying sentinel values only. The password is not a
    // password: `eden-account`'s canonical table governs the real thing, and
    // neither a real one nor a plausible one belongs in a fixture.

    const EMAIL: &str = "sentinel@example.invalid";
    const PASSWORD: &str = "Xyzzy-P4ssw0rd-SENTINEL";

    const REPLY_SESSION: &str =
        "<Reply>\n\t<Session>SENTINEL-SESSION-0123456789</Session>\n</Reply>\n";
    const REPLY_USER_ID: &str = "<Reply>\n\t<UserId>deadbeef-0001-0203-0405-060708090a0b</UserId>\n\t<ExpiresIn>3600</ExpiresIn>\n</Reply>\n";
    const REPLY_ONE_ALIAS: &str =
        "<Reply>\n\t<Row>\n\t\t<Alias>SentinelAlias</Alias>\n\t</Row>\n</Reply>\n";
    const REPLY_TOKEN: &str =
        "<Reply>\n\t<Token>cafebabe-1111-2222-3333-444455556666</Token>\n</Reply>\n";

    /// The exact error shape: top level, not wrapped, self-closing, four
    /// attributes in that order.
    const ERROR_LIVE: &str = "<Error code=\"11\" server=\"1014\" module=\"8008\" line=\"207\"/>";

    /// A bootstrapped client whose transport is the double, reached through
    /// the same `Arc<dyn HttpTransport>` erasure [`bootstrap`] produces.
    ///
    /// The `Arc<FakeTransport> -> Arc<dyn HttpTransport>` coercion is the
    /// thing under test as much as the flow is: it is what proves the erased
    /// composition is the same composition.
    fn bootstrapped(script: Vec<Answer>) -> (LivePortalClient, Arc<FakeTransport>) {
        let clock = Arc::new(FakeClock::new());
        let double = Arc::new(FakeTransport::new(clock, script));
        // `double.clone()` rather than `Arc::clone(&double)`: the unsizing
        // coercion to the trait object needs the `let`'s type annotation to
        // act on, and the fully-qualified form fixes `Self` before it can.
        let transport: Arc<dyn HttpTransport> = double.clone();
        (
            bootstrap_with_transport(transport, HostConfig::retail()),
            double,
        )
    }

    fn login() -> LoginName {
        LoginName::new(EMAIL.to_owned())
    }

    fn password() -> Password {
        Password::new(PASSWORD.to_owned())
    }

    #[test]
    fn the_erased_composition_runs_the_whole_of_leg_a() {
        let (mut client, transport) = bootstrapped(vec![
            Answer::ok(REPLY_SESSION),
            Answer::ok(REPLY_USER_ID),
            Answer::ok(REPLY_ONE_ALIAS),
            Answer::ok(REPLY_TOKEN),
        ]);

        let progress = client
            .sign_in(&login(), &password(), CreationFlags::default())
            .expect("the scripted flow succeeds");

        assert!(
            matches!(progress, Progress::Complete(_)),
            "expected a completed sign-in, got {progress:?}"
        );
        // Four requests: the erasure changed neither the sequence nor the
        // count.
        assert_eq!(transport.seen().len(), 4);
        assert!(client.session_present());
    }

    #[test]
    fn a_refused_credential_is_eden_3201_through_the_erased_client() {
        // A 4xx **with** a parsed `<Error>` on a
        // credential step. Eden says nothing about which half was wrong --
        // `lib.rs` records why that is refused rather than merely absent.
        let (mut client, transport) = bootstrapped(vec![
            Answer::ok(REPLY_SESSION),
            Answer::status(400, ERROR_LIVE),
        ]);

        let err = client
            .sign_in(&login(), &password(), CreationFlags::default())
            .expect_err("a refused credential fails");

        assert_eq!(err.code(), "EDEN-3201");
        let rendered = err.to_string().to_lowercase();
        assert!(!rendered.contains("password"), "{rendered}");
        assert!(!rendered.contains(EMAIL), "{rendered}");
        // Refusals are not retried: the credential will not become correct.
        assert_eq!(transport.seen().len(), 2);
    }

    #[test]
    fn a_429_is_eden_1305_and_is_not_retried_inside_the_operation() {
        // Not retried here on purpose: the user string promises 60 s, which
        // does not fit inside a 60 s operation budget, so it is returned for
        // the caller to retry as a **new** operation.
        let (mut client, transport) =
            bootstrapped(vec![Answer::ok(REPLY_SESSION), Answer::status(429, "")]);

        let err = client
            .sign_in(&login(), &password(), CreationFlags::default())
            .expect_err("a 429 fails");

        assert_eq!(err.code(), "EDEN-1305");
        assert_eq!(transport.seen().len(), 2);
    }

    #[test]
    fn a_malformed_response_is_eden_6201_and_never_a_partial_sign_in() {
        // A 200 whose body is not the document the step requires. The scanner
        // must refuse it rather than read past it.
        let (mut client, transport) = bootstrapped(vec![Answer::ok("<Reply>\n\t<Nonsense/>\n")]);

        let err = client
            .sign_in(&login(), &password(), CreationFlags::default())
            .expect_err("a malformed reply fails");

        assert_eq!(err.code(), "EDEN-6201");
        // It stopped at step 1: no session was taken from a document that did
        // not carry one.
        assert!(!client.session_present());
        assert_eq!(transport.seen().len(), 1);
    }

    #[test]
    fn a_transport_failure_is_eden_1302_through_the_erased_client() {
        // `NetworkError::Tls` deliberately: `flow.rs` excludes `EDEN-1302`
        // from automatic retry -- its causes (an inspecting proxy, an
        // inspecting antivirus, a wrong system clock) do not resolve
        // themselves -- so this asserts a transport classification crossing
        // the erased seam without spending 30 s of real backoff on
        // `SystemClock`. The retried classifications (`EDEN-1301`,
        // `EDEN-1303`) are exercised on the fake clock in `tests.rs`.
        let (mut client, transport) = bootstrapped(vec![Answer::Transport(NetworkError::Tls)]);

        let err = client
            .sign_in(&login(), &password(), CreationFlags::default())
            .expect_err("a TLS failure fails");

        assert_eq!(err.code(), "EDEN-1302");
        assert_eq!(transport.seen().len(), 1);
    }

    #[test]
    fn bootstrap_builds_a_loopback_client_and_reaches_no_host() {
        // Nothing dials out: this constructs and stops. `default_transport` does no
        // IO, so nothing is dialled. What it proves is that
        // `Arc<dyn HttpTransport>: HttpTransport` holds and that the default
        // form composes; what it does not prove is that a request would
        // succeed.
        let client = bootstrap(spawned("127.0.0.1"), BUILD_ID).expect("loopback is admitted");
        assert!(!client.session_present());
    }

    #[test]
    fn bootstrap_live_takes_the_hosts_the_users_permit_and_the_build_id() {
        // No test can mint a `LiveDial` (libtest rejects the live-dial flag), so
        // this pins the one live entry point's shape instead of calling it: a
        // change to what it borrows or takes is a compile error here, and the
        // permit stays borrowed, never owned.
        let live: fn(HostConfig, &LiveDial, u32) -> LivePortalClient = bootstrap_live;
        let _ = live;
    }

    #[test]
    fn bootstrap_refuses_every_configuration_that_could_leave_the_machine() {
        // The real transport never meets a non-loopback host from here.
        //
        // `bootstrap` builds a REAL transport, so every
        // host handed to it here is `.invalid` (RFC 2606) or TEST-NET
        // (RFC 5737) -- never a retail name -- so that even without this gate, nothing
        // built here could reach the game's servers. Retail's refusal follows from
        // `HostConfig::retail().is_loopback() == false`, which
        // `endpoint::tests::only_a_loopback_override_is_loopback` asserts as a pure
        // value, and the gate being `!hosts.is_loopback()`.
        for host in [
            "portal-dev.invalid",
            "192.0.2.1",
            "198.51.100.7",
            "2001:db8::1",
            "127.0.0.1.example.invalid",
            "localhost.invalid",
        ] {
            assert_eq!(
                bootstrap(spawned(host), BUILD_ID).err(),
                Some(LiveDialRequired),
                "{host}"
            );
        }
        for host in ["localhost", "::1", "127.0.0.2"] {
            assert!(bootstrap(spawned(host), BUILD_ID).is_ok(), "{host}");
        }
    }

    /// A sentinel build id; nothing here sends it.
    const BUILD_ID: u32 = 38_833;

    fn spawned(host: &str) -> HostConfig {
        HostConfig::spawned_dev(
            eden_network::http::HostOverride::from_config(host.to_owned()),
            None,
        )
    }
}
