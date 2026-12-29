//! The six endpoints, their identities, and where the target is built.
//!
//! The client's endpoint table and host rules (identity, not path; `Origin`, and endpoint #6's
//! immunity to the host override). Eden-original; the paths, hosts, methods and the
//! `/Spawned/WebGate%s` rewrite are the client's.
//!
//! # Identity is not path, and the mapping runs one way
//!
//! The replacement for "log the path": what appears in a details block, a
//! log field, a support thread and a bug report is a **stable identity** —
//! one of six `&'static str` literals. The identity is the name of the step;
//! the path is an implementation detail of the request, and for endpoint #6
//! the target *is* a bearer credential.
//!
//! So [`Endpoint`]'s `Display` is the identity, the path template is
//! `pub(crate)`, and the assembled `Target` is built at the request site and
//! moved into the transport call — never returned upward, never stored, never
//! put in a struct field or an error variant. An implementer who wants to render "the path that
//! failed" finds nothing to render.
//!
//! Restated because it is easy to misread: paths
//! #1–#5 are **not** secrets and this module does not claim they are. They go
//! through the same door because a rule that applies to one row is a rule an
//! implementer has to remember which row it applies to.

use eden_network::http::{HTTPS_PORT, HostOverride, HttpMethod, Origin, UnverifiedPortal};

/// The portal host.
pub const WEBGATE_HOST: &str = "webgate.ncplatform.net";

/// The account-site host, used by endpoint #6 only.
pub const ACCOUNT_SITE_HOST: &str = "account.arena.net";

/// The default spawned-mode port: **6601**.
pub const SPAWNED_DEFAULT_PORT: u16 = 6601;

/// The spawned-mode path prefix. `/Spawned/WebGate%s`, applied as each request
/// begins.
const SPAWNED_PREFIX: &str = "/Spawned/WebGate";

/// The ceiling on any Leg A response body.
///
/// The parser's maximum-induced-allocation question, answered once for all
/// six endpoints rather than per endpoint: they are six small XML documents,
/// the largest being an account list whose rows are one alias each. 64 KiB
/// admits thousands of aliases and still bounds a hostile server to a number
/// Eden chose. A larger response is [`BodyTooLarge`], never a truncation.
///
/// [`BodyTooLarge`]: eden_network::http::NetworkError::BodyTooLarge
pub const MAX_RESPONSE_BYTES: usize = 64 * 1024;

/// Which of the portal's six endpoints a request is.
///
/// `Display` renders the identity — `session.create`, `magic.token` — which is
/// the same six literals the logs use for `portal.op`, so a
/// screenshot and a log line join on a value that is identical in both.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Endpoint {
    /// #1 `GET /session/create.xml`, `Authorization: Arena 0`.
    SessionCreate,
    /// #2 `POST /users/login.xml`.
    UsersLogin,
    /// #3 `POST /my_account/upgrade_login.xml` — the second factor.
    LoginUpgrade,
    /// #4 `POST /my_account/game_accounts.xml`.
    AccountList,
    /// #5 `POST /my_account/token.xml`.
    AccountToken,
    /// #6 `GET account.arena.net/magic-token?…`, no `Authorization` header.
    ///
    /// Not on the sign-in path: it does not claim the operation slot
    /// (the client requires only a non-zero session id), and it is the "open my
    /// account page" affordance.
    MagicToken,
}

/// Every endpoint, in the client's order. Useful to any caller that must
/// be exhaustive — a redaction sweep, a code-table check.
pub const ALL_ENDPOINTS: [Endpoint; 6] = [
    Endpoint::SessionCreate,
    Endpoint::UsersLogin,
    Endpoint::LoginUpgrade,
    Endpoint::AccountList,
    Endpoint::AccountToken,
    Endpoint::MagicToken,
];

impl Endpoint {
    /// The stable identity. One of six literals, and the only thing about a
    /// request that may reach a user-visible surface.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::SessionCreate => "session.create",
            Self::UsersLogin => "users.login",
            Self::LoginUpgrade => "login.upgrade",
            Self::AccountList => "account.list",
            Self::AccountToken => "account.token",
            Self::MagicToken => "magic.token",
        }
    }

    /// `GET` for #1 and #6, `POST` for the rest.
    #[must_use]
    pub const fn method(self) -> HttpMethod {
        match self {
            Self::SessionCreate | Self::MagicToken => HttpMethod::Get,
            Self::UsersLogin | Self::LoginUpgrade | Self::AccountList | Self::AccountToken => {
                HttpMethod::Post
            }
        }
    }

    /// The retail host. Admissible on the diagnostics allow-list,
    /// and for #6 it is diagnostically load-bearing: `account.arena.net` is a
    /// *different host*, so "the sign-in service is up but the account site is
    /// not" is distinguishable from the message alone.
    #[must_use]
    pub const fn host(self) -> &'static str {
        match self {
            Self::MagicToken => ACCOUNT_SITE_HOST,
            _ => WEBGATE_HOST,
        }
    }

    /// The path template, before any spawned-mode rewrite.
    ///
    /// `pub(crate)`: this value is kept out of every surface above the request
    /// site.
    pub(crate) const fn path(self) -> &'static str {
        match self {
            Self::SessionCreate => "/session/create.xml",
            Self::UsersLogin => "/users/login.xml",
            Self::LoginUpgrade => "/my_account/upgrade_login.xml",
            Self::AccountList => "/my_account/game_accounts.xml",
            Self::AccountToken => "/my_account/token.xml",
            Self::MagicToken => "/magic-token",
        }
    }

    /// Builds the origin and path for one request.
    ///
    /// **All six follow the host override — a deliberate divergence.**
    /// Retail does not: in spawned mode it still sends #6, session id in the query,
    /// to the game's servers. For Eden that is the one request a dev or mock
    /// configuration would send off the machine, which Eden forbids. Plaintext can
    /// leave this machine: [`crate::bootstrap()`] admits an override only when it
    /// is loopback ([`HostConfig::is_loopback`]), but [`crate::bootstrap_live`]
    /// admits a plain-HTTP custom portal on any host, and the live start then logs
    /// a warning that names it.
    pub(crate) fn target(self, hosts: &HostConfig) -> Target {
        match hosts.over.as_ref() {
            None => Target {
                origin: Origin::secure(self.host()),
                path: self.path().to_owned(),
            },
            Some(over) => Target {
                // The unverified TLS is the custom portal's
                // alone, except that the account-site endpoint #6 follows the
                // portal and rides it too.
                // Under an override #6's host IS the portal's (above),
                // so it is the same host and port the transport was given,
                // and with a self-signed portal a verified #6 could only
                // fail. Retail (no override) and every other host stay
                // verified: only `over` can make this origin, and the
                // transport refuses it for any other host or port.
                origin: if over.unverified_tls {
                    Origin::unverified_portal(&over.portal())
                } else {
                    Origin::plain_local_override(&over.host, over.port)
                },
                path: format!("{}{}", over.prefix, self.path()),
            },
        }
    }
}

impl core::fmt::Display for Endpoint {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.id())
    }
}

/// One request's assembled origin and path.
///
/// A local at the request site. It is `pub(crate)` and it is deliberately not
/// `Clone`-into-anything that outlives the call.
pub(crate) struct Target {
    pub(crate) origin: Origin,
    pub(crate) path: String,
}

/// Which hosts the portal talks to: retail, or a spawned dev instance.
///
/// The client takes a host override, and a non-empty one switches every
/// endpoint except #6 to plain HTTP on the override port with the
/// `/Spawned/WebGate` rewrite (Eden switches #6 too — see [`Endpoint`]'s
/// `target`). The point, made structural: the downgrade is a property of the
/// **resolved host configuration**, not a per-call argument, so no
/// `eden-portal` API accepts a scheme or protocol.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct HostConfig {
    over: Option<Over>,
}

/// The operator's portal: its host and port, the path prefix every endpoint
/// takes, and whether it is reached over TLS without certificate
/// verification instead of plain HTTP.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Over {
    host: HostOverride,
    port: u16,
    prefix: String,
    unverified_tls: bool,
}

impl Over {
    fn portal(&self) -> UnverifiedPortal {
        UnverifiedPortal::for_override(&self.host, self.port)
    }
}

impl HostConfig {
    /// The retail hosts: `webgate.ncplatform.net` and `account.arena.net`,
    /// HTTPS, port 443.
    #[must_use]
    pub fn retail() -> Self {
        Self { over: None }
    }

    /// A spawned dev instance. `port` defaults to
    /// [`SPAWNED_DEFAULT_PORT`].
    ///
    /// The only route to plain HTTP anywhere in Eden runs through
    /// [`HostOverride`], which has one constructor and lives in the config /
    /// CLI parse — so a host that arrived in a response body cannot reach it.
    #[must_use]
    pub fn spawned_dev(host: HostOverride, port: Option<u16>) -> Self {
        Self::custom(host, port, None, false)
    }

    /// The operator's custom portal:
    /// `prefix` is the path every endpoint is put under (`None`: the
    /// client's `/Spawned/WebGate`); `unverified_tls` reaches it over HTTPS
    /// **without verifying its certificate** instead of plain HTTP. `port`
    /// defaults to [`SPAWNED_DEFAULT_PORT`], or 443 with TLS.
    ///
    /// As [`HostConfig::spawned_dev`], the host is a [`HostOverride`]: only
    /// the configuration parse makes one, so neither plain HTTP nor the
    /// unverified TLS is reachable from the retail configuration or from a
    /// value a server sent.
    #[must_use]
    pub fn custom(
        host: HostOverride,
        port: Option<u16>,
        prefix: Option<String>,
        unverified_tls: bool,
    ) -> Self {
        let default_port = if unverified_tls {
            HTTPS_PORT
        } else {
            SPAWNED_DEFAULT_PORT
        };
        Self {
            over: Some(Over {
                host,
                port: port.unwrap_or(default_port),
                prefix: prefix.unwrap_or_else(|| SPAWNED_PREFIX.to_owned()),
                unverified_tls,
            }),
        }
    }

    /// The custom portal reached without certificate verification, when
    /// this configuration has one: what the live transport is built with
    /// (`eden_network::http::live_transport_unverified`). `None` for retail
    /// and for a plain-HTTP override.
    #[must_use]
    pub fn unverified_portal(&self) -> Option<UnverifiedPortal> {
        self.over
            .as_ref()
            .filter(|over| over.unverified_tls)
            .map(Over::portal)
    }

    fn spawned(&self) -> Option<(&HostOverride, u16)> {
        self.over.as_ref().map(|over| (&over.host, over.port))
    }

    /// The origin the account-site link endpoint #6 returns points at:
    /// `https://account.arena.net` in retail, the
    /// override's origin otherwise, for the same reason as `Endpoint`'s
    /// `target` — the link is handed to the OS browser, which would otherwise
    /// dial the game's servers.
    pub(crate) fn account_link_origin(&self) -> Origin {
        match self.over.as_ref() {
            None => Origin::secure(ACCOUNT_SITE_HOST),
            Some(over) if over.unverified_tls => {
                Origin::secure_on_port(over.host.host(), over.port)
            }
            Some(over) => Origin::plain_local_override(&over.host, over.port),
        }
    }

    /// Whether every request this configuration can produce stays on this
    /// machine: an override that is `localhost` or a loopback IP literal.
    /// [`HostConfig::retail`] is never loopback.
    ///
    /// The literal is parsed, not pattern-matched, so `127.0.0.1.example`
    /// and `localhost.example` are not loopback. A name other than
    /// `localhost` is refused even if it would resolve to loopback: this runs
    /// before any resolver and must not depend on one.
    #[must_use]
    pub fn is_loopback(&self) -> bool {
        let Some((over, _)) = self.spawned() else {
            return false;
        };
        let host = over.host();
        if host.eq_ignore_ascii_case("localhost") {
            return true;
        }
        let bare = host
            .strip_prefix('[')
            .and_then(|h| h.strip_suffix(']'))
            .unwrap_or(host);
        bare.parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
    }
}

#[cfg(test)]
mod tests {
    use super::{ALL_ENDPOINTS, Endpoint, HostConfig};
    use eden_core::Scheme;
    use eden_network::http::{HostOverride, HttpMethod};

    #[test]
    fn the_six_identities_are_the_six_literals_ux_and_logging_share() {
        let ids: Vec<&str> = ALL_ENDPOINTS.iter().map(|e| e.id()).collect();
        assert_eq!(
            ids,
            vec![
                "session.create",
                "users.login",
                "login.upgrade",
                "account.list",
                "account.token",
                "magic.token",
            ]
        );
    }

    #[test]
    fn an_identity_never_renders_as_a_path() {
        // The added check: if an identity ever renders
        // as a path, this fails before a credential is anywhere near it.
        for endpoint in ALL_ENDPOINTS {
            let rendered = endpoint.to_string();
            assert!(!rendered.contains('/'), "{rendered} looks like a path");
            assert!(!rendered.contains('?'), "{rendered} looks like a target");
            assert!(!rendered.contains(".xml"), "{rendered} looks like a path");
        }
    }

    #[test]
    fn no_path_contains_a_query_separator() {
        // `path` never contains '?'. Endpoint #6 is the
        // one that would, and its query is a separate `Opaque`.
        for endpoint in ALL_ENDPOINTS {
            assert!(!endpoint.path().contains('?'), "{endpoint} carries a query");
        }
    }

    #[test]
    fn methods_match_the_portal_protocol() {
        assert_eq!(Endpoint::SessionCreate.method(), HttpMethod::Get);
        assert_eq!(Endpoint::MagicToken.method(), HttpMethod::Get);
        for endpoint in [
            Endpoint::UsersLogin,
            Endpoint::LoginUpgrade,
            Endpoint::AccountList,
            Endpoint::AccountToken,
        ] {
            assert_eq!(endpoint.method(), HttpMethod::Post);
        }
    }

    #[test]
    fn retail_targets_are_https_on_the_two_expected_hosts() {
        let hosts = HostConfig::retail();
        let t = Endpoint::UsersLogin.target(&hosts);
        assert_eq!(t.origin.scheme(), Scheme::Https);
        assert_eq!(t.origin.host(), "webgate.ncplatform.net");
        assert_eq!(t.path, "/users/login.xml");

        let t = Endpoint::MagicToken.target(&hosts);
        assert_eq!(t.origin.host(), "account.arena.net");
        assert_eq!(t.path, "/magic-token");
    }

    #[test]
    fn a_host_override_rewrites_all_six_endpoints_including_six() {
        // Retail sends #6 to `account.arena.net` even in spawned mode.
        // Eden does not: a dev or mock configuration must never
        // produce a request -- or a link -- to a host of the game's servers.
        let hosts =
            HostConfig::spawned_dev(HostOverride::from_config("127.0.0.1".to_owned()), None);

        for endpoint in ALL_ENDPOINTS {
            let t = endpoint.target(&hosts);
            assert_eq!(t.origin.scheme(), Scheme::Http, "{endpoint}");
            assert_eq!(t.origin.host(), "127.0.0.1", "{endpoint}");
            assert_eq!(t.origin.port(), 6601, "{endpoint}");
            assert_eq!(
                t.path,
                format!("/Spawned/WebGate{}", endpoint.path()),
                "{endpoint}"
            );
        }
        assert_eq!(
            hosts.account_link_origin().to_string(),
            "http://127.0.0.1:6601"
        );
        assert_eq!(
            HostConfig::retail().account_link_origin().to_string(),
            "https://account.arena.net"
        );
    }

    /// The limits on the unverified TLS, at the request
    /// site. (1) Retail has no way to it: no endpoint's origin is
    /// unverified (#6 is verified HTTPS to `account.arena.net`) and the
    /// configuration names no portal for the transport. (2) With a custom
    /// TLS portal every endpoint is the unverified origin of exactly that
    /// host and port — the account-site one (#6) included,
    /// since its host is the portal's — and the written prefix is used; a
    /// plain override stays plain HTTP under the spawned prefix. Hosts are
    /// `.invalid`; nothing connects. Catches #6 verified against a self-signed
    /// portal, or an unverified origin for any host but the portal's.
    #[test]
    fn unverified_tls_is_the_custom_portals_alone_endpoint_6_included() {
        let retail = HostConfig::retail();
        assert_eq!(retail.unverified_portal(), None);
        for endpoint in ALL_ENDPOINTS {
            let target = endpoint.target(&retail);
            assert!(!target.origin.is_unverified(), "{endpoint}");
            assert_eq!(target.origin.scheme(), Scheme::Https, "{endpoint}");
        }
        assert_eq!(
            Endpoint::MagicToken.target(&retail).origin.host(),
            "account.arena.net"
        );
        let host = || HostOverride::from_config("portal.invalid".to_owned());
        let tls = HostConfig::custom(host(), Some(8443), Some("/gate".to_owned()), true);
        let portal = tls.unverified_portal().expect("the configured portal");
        assert_eq!((portal.host(), portal.port()), ("portal.invalid", 8443));
        for endpoint in ALL_ENDPOINTS {
            let target = endpoint.target(&tls);
            assert_eq!(
                (
                    target.origin.host(),
                    target.origin.port(),
                    target.origin.scheme()
                ),
                ("portal.invalid", 8443, Scheme::Https),
                "{endpoint}"
            );
            assert!(target.origin.is_unverified(), "{endpoint}");
            assert_eq!(target.path, format!("/gate{}", endpoint.path()));
        }
        assert!(!tls.account_link_origin().is_unverified());
        assert_eq!(
            HostConfig::custom(host(), None, None, true)
                .unverified_portal()
                .map(|p| p.port()),
            Some(443)
        );
        let plain = HostConfig::custom(host(), None, None, false);
        assert_eq!(plain, HostConfig::spawned_dev(host(), None));
        assert_eq!(plain.unverified_portal(), None);
        let target = Endpoint::SessionCreate.target(&plain);
        assert_eq!(target.origin.scheme(), Scheme::Http);
        assert_eq!(target.path, "/Spawned/WebGate/session/create.xml");
    }

    #[test]
    fn only_a_loopback_override_is_loopback() {
        let spawned =
            |host: &str| HostConfig::spawned_dev(HostOverride::from_config(host.to_owned()), None);
        for host in [
            "127.0.0.1",
            "127.8.9.10",
            "localhost",
            "LOCALHOST",
            "::1",
            "[::1]",
        ] {
            assert!(spawned(host).is_loopback(), "{host}");
        }
        for host in [
            "dev.local",
            "10.0.0.1",
            "0.0.0.0",
            "127.0.0.1.example.invalid",
            "localhost.example.invalid",
            "webgate.ncplatform.net",
            "",
        ] {
            assert!(!spawned(host).is_loopback(), "{host}");
        }
        assert!(!HostConfig::retail().is_loopback());
    }

    #[test]
    fn the_spawned_port_is_overridable() {
        let hosts = HostConfig::spawned_dev(
            HostOverride::from_config("dev.local".to_owned()),
            Some(8080),
        );
        assert_eq!(Endpoint::UsersLogin.target(&hosts).origin.port(), 8080);
    }
}
