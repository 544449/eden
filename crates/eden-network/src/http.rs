//! The portal's transport seam: one request in, one response or one
//! classification out.
//!
//! No credential is recognised here. Eden-original.
//!
//! # Why this is a second seam and not a widening of the first
//!
//! The portal path is HTTP, while the asset and auth paths go over the game's
//! own sockets, which [`crate::transport`] carries. So there are two seams.
//!
//! # What is here and what is not
//!
//! Here: the trait, the request and response types, the error classification,
//! and the `Origin` construction rules. In `client`, and reachable only as
//! [`RustlsTransport`]: the one real implementation — Eden's own HTTP/1.1
//! writer over `rustls` since `WinHTTP`'s header case, set
//! and order became required, which `ureq` cannot produce (see that type's module docs).
//!
//! TLS is `rustls` with `rustls-graviola` and `webpki-roots` (see
//! [`provider`]).
//!
//! `eden-portal`'s state machine and its in-crate double need no TLS crate:
//! `PortalClient` is generic over this trait. The host negotiates **no ALPN**,
//! so HTTP/1.1 is sufficient. It sends `close_notify` cleanly, which Eden must
//! not come to depend on — a missing `close_notify` is common in the wild and
//! must not surface as [`NetworkError::Io`].
//!
//! # Certificate verification is a requirement of this seam
//!
//! Not a property of whichever crate ends up underneath it.
//! The password is Base64 of UTF-8 — not hashed, not salted,
//! not challenged — so confidentiality rests entirely on TLS. **No Eden
//! configuration key, environment variable, CLI flag or cargo feature may reach
//! a disabled or custom certificate verifier**, and no test needs one, because
//! every portal test substitutes this trait for `eden-portal`'s own double.
//! `tests::no_certificate_verification_escape_hatch_exists` is the standing
//! negative check.
//!
//! # The deadline: configure the client, never wrap the call
//!
//! > `eden-network` sets the deadline **on the HTTP client, per request**. It
//! > must not wrap [`HttpTransport::execute`] in `tokio::time::timeout`, in a
//! > watchdog thread, or in any other construct that abandons a call still
//! > running.
//!
//! The argument: a blocking client call keeps its bounded-IO-pool
//! slot until it returns on its own, **and that pool is shared with container
//! IO**. Cancelling the await does not
//! cancel the call. A portal host that completes a TCP connection and then
//! never answers therefore pins a slot that unrelated asset reads are queueing
//! for; under a bounded five-attempt retry policy, five attempts pin five. The
//! symptom is a hung sign-in with container reads stuck behind it, which is
//! the hardest possible way to find this. A watchdog thread is the same bug
//! with more machinery and is refused for the same reason.
//!
//! The name lookup is the one step that takes no timeout. It runs on a thread
//! of its own, outside that pool, and the call returns
//! [`TimeoutPhase::Resolve`] on time; the lookup ends when the system ends it.
//!
//! # Two `NetworkError` types in one crate
//!
//! [`NetworkError`] here is **not** [`crate::NetworkError`]. That one is the
//! file service's (`ConnectFailed`, `ConnectionLost`, …); this one is the
//! portal leg's. The two legs must not share a stack, so they do not share an error either — but
//! the shared *name* is a hazard, and whether they should be unified under one
//! module-qualified vocabulary is left open rather
//! than decided here. Always spell this one `http::NetworkError`.

use core::fmt;
use core::time::Duration;

use eden_core::{Endpoint, Opaque, Scheme};

mod client;
// Graviola or the pure-Rust fallback.
pub mod provider;
pub mod response;
// The exception to certificate verification, for a custom portal only.
mod unverified;

pub use client::{PRODUCT_NAME, REQUEST_HEADER_ORDER, RustlsTransport, user_agent};
pub use unverified::UnverifiedPortal;

/// The transport Eden uses when the caller supplies none. **Loopback only**;
/// a run against real hosts uses [`live_transport`].
///
/// It returns the **seam's own type**, never [`RustlsTransport`]:
/// a constructor naming the concrete TLS-backed type would change when the TLS
/// crate changed, and the TLS crate is `eden-network`'s concern, so it belongs
/// on this side of the boundary.
///
/// # It starts nothing
///
/// No socket, no name resolution, no TLS handshake, and the first `execute`
/// opens the first connection. Callable in a test without reaching a host
/// — and a default-built transport *cannot* reach a
/// non-loopback host at all.
///
/// # It takes the build id
///
/// The function was nullary so that a caller can start the transport but not
/// configure it. It has grown one parameter, and that still holds. The
/// parameter is the build id for the `User-Agent` retail sends. **It is
/// identity, not configuration**: it reaches exactly one header value, and no
/// verifier setting, root store, proxy, redirect policy or other header — so
/// `eden-portal` still gains 'start it', not 'configure it'. It must be the
/// same value the auth connect header sends; two different build ids on one
/// client is a discriminator of its own.
#[must_use]
pub fn default_transport(build_id: u32) -> std::sync::Arc<dyn HttpTransport> {
    std::sync::Arc::new(RustlsTransport::new(build_id))
}

/// [`default_transport`] with the user's [`LiveDial`] lent, for a run against
/// real hosts only. The build id comes first, as in [`default_transport`].
///
/// [`LiveDial`]: crate::transport::dial::LiveDial
#[must_use]
pub fn live_transport(
    build_id: u32,
    permit: &crate::transport::dial::LiveDial,
) -> std::sync::Arc<dyn HttpTransport> {
    std::sync::Arc::new(RustlsTransport::new(build_id).with_live_dial(permit))
}

/// [`live_transport`] that may also reach `portal` — the operator's custom
/// portal, and nothing else — over TLS without verifying its certificate
/// (`unverified`'s module docs). Every other origin is
/// verified as [`live_transport`] verifies it.
#[must_use]
pub fn live_transport_unverified(
    build_id: u32,
    permit: &crate::transport::dial::LiveDial,
    portal: &UnverifiedPortal,
) -> std::sync::Arc<dyn HttpTransport> {
    std::sync::Arc::new(
        RustlsTransport::new(build_id)
            .with_live_dial(permit)
            .with_unverified_portal(portal),
    )
}

/// The two methods the portal path uses.
///
/// The set is closed at two: `GET` for `/session/create.xml` and for endpoint
/// #6, `POST` for the rest.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum HttpMethod {
    /// `method` 0.
    Get,
    /// `method` 1.
    Post,
}

impl HttpMethod {
    /// The wire spelling, and the closed set the `http.method` log field
    /// draws from.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
        }
    }
}

impl fmt::Display for HttpMethod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An operator-supplied host, and the **only** thing that can become a plain
/// HTTP [`Origin`].
///
/// `Scheme::Http` has no constructor reachable from a
/// response value. This type is built in exactly one place — the config / CLI
/// parse — so a `&str` produced by the XML scanner cannot become one without
/// somebody writing [`HostOverride::from_config`], which is one grep:
///
/// ```text
/// rg -n 'HostOverride::from_config' crates/
/// ```
///
/// The value it wraps is the operator's host override.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct HostOverride(String);

impl HostOverride {
    /// The one constructor. Named for the audit, not for the reader.
    ///
    /// Call sites are expected to number exactly one, in whatever parses
    /// Eden's configuration or command line. Anything else is a review
    /// failure, because the type's whole value is that a server-controlled
    /// string cannot reach it.
    #[must_use]
    pub fn from_config(host: String) -> Self {
        Self(host)
    }

    /// The host name, for building an [`Origin`].
    #[must_use]
    pub fn host(&self) -> &str {
        &self.0
    }
}

/// Scheme, host and port as **one** value, constructible two ways and no
/// others.
///
/// Retail downgrades **only** when a host override is configured, not from a
/// per-call argument. Three free fields beside each other would be a widening
/// of exactly that shape.
///
/// There is deliberately no `Origin::from_str`, no `Origin::parse`, and no
/// constructor reachable from a value that arrived in a response body.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Origin {
    scheme: Scheme,
    host: String,
    port: u16,
    /// HTTPS whose certificate is not verified: only
    /// [`Origin::unverified_portal`] sets it.
    unverified: bool,
}

/// The default HTTPS port, and the port every portal endpoint uses in
/// production.
pub const HTTPS_PORT: u16 = 443;

/// The default plain-HTTP port (loopback mocks and dev overrides only).
pub const HTTP_PORT: u16 = 80;

impl Origin {
    /// The only route to HTTPS, and the default for every endpoint.
    #[must_use]
    pub fn secure(host: &str) -> Self {
        Self::secure_on_port(host, HTTPS_PORT)
    }

    /// HTTPS on an explicit port. Exists for tests; production uses
    /// [`Origin::secure`].
    #[must_use]
    pub fn secure_on_port(host: &str, port: u16) -> Self {
        Self {
            scheme: Scheme::Https,
            host: host.to_owned(),
            port,
            unverified: false,
        }
    }

    /// HTTPS to the operator's custom portal **without verifying its
    /// certificate**. The only route to it, and it takes
    /// the [`UnverifiedPortal`] the transport was given
    /// (`RustlsTransport::with_unverified_portal`), which is built only from
    /// a [`HostOverride`].
    #[must_use]
    pub fn unverified_portal(portal: &UnverifiedPortal) -> Self {
        Self {
            scheme: Scheme::Https,
            host: portal.host().to_owned(),
            port: portal.port(),
            unverified: true,
        }
    }

    /// Whether this origin's certificate is not verified
    /// ([`Origin::unverified_portal`]).
    #[must_use]
    pub const fn is_unverified(&self) -> bool {
        self.unverified
    }

    /// The only route to plaintext HTTP. Named for what it is.
    ///
    /// The host cannot be an arbitrary `&str` — see [`HostOverride`]. Retail's
    /// spawned mode uses a launch parameter or the default **6601**; the port
    /// is the caller's because that parameter is.
    #[must_use]
    pub fn plain_local_override(host: &HostOverride, port: u16) -> Self {
        Self {
            scheme: Scheme::Http,
            host: host.host().to_owned(),
            port,
            unverified: false,
        }
    }

    /// The scheme. Read-only: it is never set on its own.
    #[must_use]
    pub const fn scheme(&self) -> Scheme {
        self.scheme
    }

    /// The host name. On the diagnostics allow-list.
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

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let default_port = match self.scheme {
            Scheme::Https => HTTPS_PORT,
            Scheme::Http => HTTP_PORT,
        };
        if self.port == default_port {
            write!(f, "{}://{}", self.scheme.as_str(), self.host)
        } else {
            write!(f, "{}://{}:{}", self.scheme.as_str(), self.host, self.port)
        }
    }
}

/// One portal request, as a value.
///
/// Being a *value* is what makes the seam testable: a loopback HTTP
/// server cannot observe the exact XML bytes, the exact `Authorization` value,
/// or the budget, and those are the wire facts.
///
/// `#[derive(Debug)]` is safe and is the point of [`Opaque`]'s redacting
/// `Debug`: `debug!(?req)` prints
/// `[redacted header value]` and moves on.
#[derive(Debug)]
pub struct HttpRequest<'a> {
    /// `GET` or `POST`.
    pub method: HttpMethod,
    /// Scheme, host and port as one value. See [`Origin`].
    pub origin: &'a Origin,
    /// The path. **Never contains `'?'`** — the query is a separate field and
    /// must stay separable. Violating this is a
    /// caller defect; [`HttpRequest::endpoint`] renders whatever it is given.
    pub path: &'a str,
    /// The query string, without its leading `'?'`. Opaque because for
    /// endpoint #6 the query *is* the bearer credential (never log the URL, not
    /// even the request line).
    pub query: Option<Opaque<'a>>,
    /// Header name / value pairs. Exactly one is ever sent by this path
    /// (`Authorization`), and the value is opaque because
    /// `Arena <session>` is a bearer credential and this
    /// crate never recognises the scheme.
    pub headers: &'a [(&'a str, Opaque<'a>)],
    /// The request body. Opaque because it is one `format!` away from the
    /// Base64 password.
    pub body: Opaque<'a>,
    /// Caller-supplied ceiling. A larger response is an error
    /// ([`NetworkError::BodyTooLarge`]), never a truncation: it bounds the
    /// allocation one response can induce.
    pub max_response_bytes: usize,
    /// Wall-clock budget for this request, end to end.
    ///
    /// The eighth load-bearing field. Chosen in `eden-portal`
    /// (policy), enforced here (mechanism) — which is what makes the
    /// policy / mechanism split expressible at all. A `Duration`, not an `Instant`: the transport
    /// has to translate it into the client's own phase timeouts anyway, it
    /// needs no shared clock, and it is trivially assertable in a double.
    ///
    /// **It is per *request*.** `eden-portal` also holds an operation-level
    /// budget and passes `min(per_request, remaining_operation)`, so a whole
    /// sign-in cannot exceed the operation budget however many attempts it
    /// makes.
    pub budget: Duration,
}

impl HttpRequest<'_> {
    /// The loggable projection of this request's target.
    ///
    /// Scheme, host and path; the query is recorded as *existing* and never as
    /// a value. This is the type of the `endpoint` log field,
    /// and it is the only rendering of a target this crate may produce.
    #[must_use]
    pub fn endpoint(&self) -> Endpoint<'_> {
        if self.query.is_some() {
            Endpoint::with_elided_query(self.origin.scheme(), self.origin.host(), self.path)
        } else {
            Endpoint::new(self.origin.scheme(), self.origin.host(), self.path)
        }
    }
}

/// One portal response.
///
/// A status and a complete body: the response is taken whole.
///
/// **No headers come back.** The portal reads the status and the body; the
/// hand-written scanner does the rest. A returned header map would be a
/// surface with no consumer and a place for `Set-Cookie` to look meaningful.
#[derive(Clone, PartialEq, Eq)]
pub struct HttpResponse {
    /// The HTTP status. On the diagnostics allow-list.
    pub status: u16,
    /// The body. Never longer than the request's `max_response_bytes`.
    pub body: Vec<u8>,
}

// The portal's answers hold the session's values: only the length is printed.
impl fmt::Debug for HttpResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpResponse")
            .field("status", &self.status)
            .field("body", &format_args!("[{} bytes]", self.body.len()))
            .finish()
    }
}

/// Which phase of a request ran out of budget.
///
/// Retail's times are given where they are known.
///
/// `#[non_exhaustive]`: Eden's own vocabulary over a client crate's phases,
/// and a client that grows a phase should not be a breaking change.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[non_exhaustive]
pub enum TimeoutPhase {
    /// DNS. Retail waits without limit, so this is a divergence worth being
    /// able to name when it fires.
    Resolve,
    /// TCP connect. Retail: 60 s.
    Connect,
    /// TLS handshake. A stalled handshake is a proxy or an interception
    /// appliance, not an unreachable
    /// host — a different fact with a different remedy.
    TlsHandshake,
    /// Request line, headers and body written. Retail: 30 s.
    SendRequest,
    /// "The host accepted the connection and never answered." Status line and
    /// headers.
    ReceiveHeaders,
    /// "The body stalled halfway." The case a single `Receive` variant
    /// flattens away.
    ReceiveBody,
    /// The whole-request budget elapsed without any single phase exceeding its
    /// own share — and the honest fallback where the client provides no
    /// attribution at all.
    Overall,
}

impl TimeoutPhase {
    /// The closed `&'static str` set the `net.phase` log field draws from.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Resolve => "resolve",
            Self::Connect => "connect",
            Self::TlsHandshake => "tls",
            Self::SendRequest => "send",
            Self::ReceiveHeaders => "receive_headers",
            Self::ReceiveBody => "receive_body",
            Self::Overall => "overall",
            // A phase added to this `#[non_exhaustive]` enum without a
            // spelling would otherwise not compile, which is the right
            // failure: an unnamed phase must not silently become "overall".
        }
    }
}

impl fmt::Display for TimeoutPhase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// How a portal request failed, as a **classification** rather than a message.
///
/// # Why there is no `#[from]`
///
/// Built by a hand-written `match` over the client crate's error, never by
/// `#[from]`. `#[from]` keeps the foreign value in `source()`, and `tracing`'s
/// `%err` or any `{:?}` over the chain then prints whatever that crate decided
/// to include — historically the request URL, which for endpoint #6 is a live
/// session id. The same point from the other side: a client
/// whose only failure information is a formatted string is **disqualifying**,
/// because it forces a choice between losing the classification and retaining
/// a URL-bearing string.
///
/// So no variant carries a `#[source]`, and no variant carries a host, a
/// target, a header or a body. What a caller needs to *say* about the failure
/// it already knows: it chose the endpoint.
///
/// # Why this does not implement `Classify`
///
/// [`Status`](NetworkError::Status) cannot be classified here. The code table
/// maps 5xx to `EDEN-1304`, 429 to `EDEN-1305`, 404 to `EDEN-6202` and
/// 4xx to `EDEN-3201` **or** `EDEN-3202` depending on whether the body carried
/// an `<Error>` element — which is a fact about the portal's XML, one layer
/// up, so it belongs in `eden-portal`, and a partial `Classify` impl
/// that guessed on `Status` would be an invented meaning. `eden-portal` maps this enum to its own
/// codes; see `eden_portal::PortalError`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum NetworkError {
    /// DNS failure, no route, or the connection was refused.
    #[error("could not connect to the portal host")]
    Connect,

    /// The TLS handshake failed: a certificate that did not verify, a
    /// protocol mismatch, an interception appliance.
    ///
    /// Distinct from [`Connect`](NetworkError::Connect) because the remedies
    /// are unrelated and none of TLS's causes resolve themselves
    /// (`EDEN-1302` is not retried automatically).
    #[error("the TLS handshake with the portal host failed")]
    Tls,

    /// The request's `budget` elapsed.
    #[error("the request exceeded its budget during {phase}")]
    Timeout {
        /// Which phase. Where the client provides no attribution the answer
        /// is [`TimeoutPhase::Overall`] — **never a guess, and never
        /// flattened into whichever variant reads best.**
        phase: TimeoutPhase,
    },

    /// The socket failed mid-exchange: a reset, a close before the body was
    /// complete, an OS-level write failure — or the reply broke HTTP/1.1
    /// framing ([`response`]'s table).
    #[error("the connection to the portal host failed mid-request")]
    Io,

    /// The exchange completed and the server answered with a non-success
    /// status.
    ///
    /// Carried verbatim and uninterpreted. The status *code* is on
    /// the diagnostics allow-list; deciding what it means is
    /// `eden-portal`'s.
    #[error("the portal host answered with HTTP {0}")]
    Status(u16),

    /// The response body exceeded the request's `max_response_bytes`.
    ///
    /// An error, never a truncation. The limit is Eden's own
    /// number and carries nothing from the server, so it is safe to render.
    #[error("the response body exceeded the {limit}-byte ceiling")]
    BodyTooLarge {
        /// The ceiling the request set.
        limit: usize,
    },

    /// The dial policy refused the origin before any lookup
    /// ([`crate::transport::dial`]): not loopback, and no `LiveDial`
    /// was lent. Nothing was sent. Carries no host.
    #[error(
        "the request was not attempted: the host is not loopback and no live-dial permit was given"
    )]
    DialRefused,

    /// This crate's test build refused a host the loopback fence does not admit
    /// (`transport::dial::test_fence`). Exists only under `cfg(test)`, so a
    /// test can tell the fence from the policy: without the policy a refusal
    /// test fails here instead of dialling out.
    #[cfg(test)]
    #[error("test fence: only loopback hosts are reachable from tests")]
    TestFenced,
}

/// The request/response pipe, and nothing above it.
///
/// One implementation over a blocking HTTP client, one double in
/// `eden-portal`'s `#[cfg(test)]` code. No `ureq`, `rustls` or `http` type
/// appears in this trait, its arguments, its results, or its error.
///
/// # Why `execute` is blocking and takes `&self`
///
/// The portal permits exactly one operation in flight — the active operation is
/// a single global slot and every entry point requires it to be free. There is
/// no concurrency to express, so there is no future to return. That is the
/// whole reason the portal needs no async runtime.
///
/// # Redirects are not followed
///
/// Following a redirect is the mechanism by which an `Authorization` header
/// reaches a host that should never see it, and it hands Eden a URL it never
/// chose which may then land in an error or a log.
/// Endpoint #6 returns its token in a *body*, not a redirect, and nothing else
/// in the portal path needs them, so this costs nothing.
pub trait HttpTransport: Send + Sync + fmt::Debug {
    /// Performs one request.
    ///
    /// # Errors
    ///
    /// [`NetworkError`], as a classification. Implementations enforce
    /// `req.max_response_bytes` and `req.budget` themselves — the budget by
    /// **configuring the client**, never by wrapping this call; see the
    /// [module docs](self).
    fn execute(&self, req: &HttpRequest<'_>) -> Result<HttpResponse, NetworkError>;
}

/// So that a caller can keep a handle on a transport it also hands to a
/// client — which is how a test inspects the requests a double was given.
impl<T: HttpTransport + ?Sized> HttpTransport for std::sync::Arc<T> {
    fn execute(&self, req: &HttpRequest<'_>) -> Result<HttpResponse, NetworkError> {
        (**self).execute(req)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        HTTPS_PORT, HostOverride, HttpMethod, HttpRequest, NetworkError, Origin, TimeoutPhase,
    };
    use core::time::Duration;
    use eden_core::{Opaque, Scheme};

    fn request<'a>(
        origin: &'a Origin,
        path: &'a str,
        query: Option<Opaque<'a>>,
    ) -> HttpRequest<'a> {
        HttpRequest {
            method: HttpMethod::Get,
            origin,
            path,
            query,
            headers: &[],
            body: Opaque::new(&[], "request body"),
            max_response_bytes: 64 * 1024,
            budget: Duration::from_secs(10),
        }
    }

    #[test]
    fn secure_is_the_default_and_the_port_is_443() {
        let o = Origin::secure("webgate.ncplatform.net");
        assert_eq!(o.scheme(), Scheme::Https);
        assert_eq!(o.port(), HTTPS_PORT);
        assert_eq!(o.to_string(), "https://webgate.ncplatform.net");
    }

    #[test]
    fn plain_http_is_reachable_only_through_a_host_override() {
        // Retail's developer mode: plain HTTP, port 6601. A seam that
        // hard-coded HTTPS could not express that -- which is why the
        // downgrade exists at all.
        let over = HostOverride::from_config("localhost".to_owned());
        let o = Origin::plain_local_override(&over, 6601);
        assert_eq!(o.scheme(), Scheme::Http);
        assert_eq!(o.port(), 6601);
        assert_eq!(o.to_string(), "http://localhost:6601");
    }

    #[test]
    fn the_debug_of_a_request_renders_no_credential() {
        // In this crate's own test binary: assert on what the type *can*
        // render. Needs no socket.
        let origin = Origin::secure("webgate.ncplatform.net");
        let session = Opaque::new(b"Arena SENTINEL-SESSION-0123456789", "header value");
        let body = Opaque::new(
            b"<Password>WHl6enktUDRzc3cwcmQtU0VOVElORUw=</Password>",
            "request body",
        );
        let headers = [("Authorization", session)];

        let req = HttpRequest {
            method: HttpMethod::Post,
            origin: &origin,
            path: "/users/login.xml",
            query: None,
            headers: &headers,
            body,
            max_response_bytes: 64 * 1024,
            budget: Duration::from_secs(10),
        };

        let rendered = format!("{req:?}");
        assert!(rendered.contains("[redacted header value]"));
        assert!(rendered.contains("[redacted request body]"));
        assert!(!rendered.contains("SENTINEL"));
        // The Base64 form too -- a derived form is redacted as well.
        assert!(!rendered.contains("WHl6enkt"));
        // The path is admissible at this seam and is what makes the span
        // useful.
        assert!(rendered.contains("/users/login.xml"));
    }

    /// The portal's answers hold the session's values.
    #[test]
    fn the_debug_of_a_response_renders_no_body() {
        let answer = super::HttpResponse {
            status: 200,
            body: b"AB".to_vec(),
        };
        let rendered = format!("{answer:?}");
        assert!(!rendered.contains("65, 66"), "{rendered}");
        assert!(rendered.contains("200") && rendered.contains("2 bytes"));
    }

    #[test]
    fn the_endpoint_projection_never_carries_the_query() {
        // The regression test at the seam: endpoint #6's query is the
        // credential, and the only rendering of the target records that one
        // existed.
        let origin = Origin::secure("account.arena.net");
        let query = Opaque::new(
            b"session=SENTINEL-SESSION-0123456789&client_id=gw1_game",
            "query",
        );
        let req = request(&origin, "/magic-token", Some(query));

        let rendered = req.endpoint().to_string();
        assert_eq!(rendered, "https://account.arena.net/magic-token?…");
        assert!(!rendered.contains("SENTINEL"));
        assert!(!rendered.contains("session="));

        // And with no query, no marker.
        let origin = Origin::secure("webgate.ncplatform.net");
        let req = request(&origin, "/session/create.xml", None);
        assert_eq!(
            req.endpoint().to_string(),
            "https://webgate.ncplatform.net/session/create.xml"
        );
    }

    #[test]
    fn no_network_error_variant_renders_a_target_a_host_or_a_credential() {
        // Every portal variant, constructed with sentinel-adjacent material
        // where a variant can carry any, and both renderings checked.
        let all = [
            NetworkError::Connect,
            NetworkError::Tls,
            NetworkError::Timeout {
                phase: TimeoutPhase::ReceiveHeaders,
            },
            NetworkError::Io,
            NetworkError::Status(503),
            NetworkError::BodyTooLarge { limit: 65_536 },
        ];

        for err in all {
            let display = err.to_string();
            let debug = format!("{err:?}");
            for rendered in [&display, &debug] {
                assert!(!rendered.contains("SENTINEL"));
                assert!(!rendered.contains("webgate"));
                assert!(!rendered.contains("account.arena.net"));
                assert!(!rendered.contains("Arena "));
                assert!(!rendered.contains("magic-token"));
                assert!(!rendered.contains("://"));
            }
            // No `#[source]` anywhere: a foreign error in the chain is how a
            // request URL gets printed by `%err`.
            assert!(std::error::Error::source(&err).is_none());
        }
    }

    #[test]
    fn every_timeout_phase_has_a_distinct_spelling() {
        let all = [
            TimeoutPhase::Resolve,
            TimeoutPhase::Connect,
            TimeoutPhase::TlsHandshake,
            TimeoutPhase::SendRequest,
            TimeoutPhase::ReceiveHeaders,
            TimeoutPhase::ReceiveBody,
            TimeoutPhase::Overall,
        ];
        let mut spellings: Vec<&str> = all.iter().map(|p| p.as_str()).collect();
        let count = spellings.len();
        spellings.sort_unstable();
        spellings.dedup();
        assert_eq!(spellings.len(), count, "two phases share a spelling");
        assert_eq!(count, 7, "the design enumerates seven");
    }

    #[test]
    fn no_certificate_verification_escape_hatch_exists() {
        // Certificate verification is a requirement of this seam, not
        // a property of the crate underneath it, and no config key, env var,
        // CLI flag or feature may reach a disabled or custom verifier.
        //
        // Honest ranking: this is a **lexical
        // backstop with false negatives**, not a compile-time guarantee.
        //
        // What Eden links is `rustls` itself, whose escape hatches are `ClientConfig`'s
        // `dangerous` accessor and the builder's custom-verifier setter. Both
        // are needles now (this comment tripped the first one when it spelled
        // the call out); the `ureq` one stays, in case it returns.
        //
        // The needles are split so that this test's own source does not
        // match them.
        let needles = [
            concat!("danger_accept", "_invalid_certs"),
            concat!("dangerous_", "configuration"),
            concat!("Dangerous", "ClientConfig"),
            concat!("ServerCert", "Verifier"),
            concat!("with_no_client", "_auth_and_no_cert_verify"),
            concat!("set_certificate", "_verifier"),
            concat!("accept_invalid", "_hostnames"),
            concat!(".danger", "ous()"),
            concat!("with_custom_certificate", "_verifier"),
            // `ureq::tls::TlsConfigBuilder`'s.
            concat!("disable_", "verification"),
        ];

        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut checked = 0usize;
        let mut exception = false;
        let mut stack = vec![src];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).expect("crate src is readable") {
                let path = entry.expect("readable entry").path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.extension().is_none_or(|e| e != "rs") {
                    continue;
                }
                // The one file that may
                // name a verifier — the custom portal's, `http/unverified.rs`.
                // Any other file doing so still fails here.
                if path.ends_with("http/unverified.rs") {
                    exception = true;
                    continue;
                }
                let text = std::fs::read_to_string(&path).expect("source is utf-8");
                for needle in needles {
                    assert!(
                        !text.contains(needle),
                        "{} names {needle}: the default build has no route to a \
                         disabled or custom certificate verifier",
                        path.display()
                    );
                }
                checked = checked.saturating_add(1);
            }
        }

        // Positive control: a scan of nothing passes trivially.
        assert!(
            checked >= 8,
            "expected to have scanned the crate, saw {checked} files"
        );
        assert!(
            exception,
            "the one excepted file was not found: was it moved?"
        );
    }
}
