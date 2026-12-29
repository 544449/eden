//! `Endpoint` — the only loggable projection of a request target.
//!
//! URLs are carried in `eden_core::Endpoint`, whose `Display`/`Debug` render
//! scheme, host and path only, as narrowed below. Eden-original.
//!
//! # Why there is no `expose_url`
//!
//! For endpoint #6 the target *is* a bearer credential, and the fix is
//! structural rather than an elision — **the assembled target must not exist as
//! a value above the transport seam at all**.
//!
//! So this type has **no query field and no `expose_url`**. There is no full
//! URL to expose, because the seam keeps `path` and `query` separate
//! and the query crosses as
//! [`Opaque`](crate::Opaque), which cannot be rendered at all. The
//! "query elided unconditionally" rule is satisfied by there being nothing to
//! elide; [`Endpoint::with_elided_query`] records only that a query *existed*,
//! which the logging rules already admit as `session.present`.
//!
//! # What this type is not
//!
//! It is **not** the endpoint *identity*. The user-visible and support-facing name of a portal step is one of six
//! `&'static str` literals (`session.create`, `magic.token`, …), which
//! survives a path change and carries strictly more information than a path.
//! That enum belongs beside the endpoints it names, in `eden-portal`.
//!
//! `Endpoint` is the *transport-side* rendering: endpoint #6's `path`
//! component (`/magic-token`) is safe at the transport seam and is simply not
//! what UX renders, and `eden-network`'s `net.request` span has an
//! `endpoint` field spelled `%Endpoint`. This is that field's type.

use core::fmt;

/// The two protocols the portal path can speak.
///
/// The client's web protocol: `1` is HTTPS. Closed at two: the client has no
/// third value and a widening here would be a widening of the one thing the
/// downgrade rule exists to narrow.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Scheme {
    /// Protocol value 1. The default for every endpoint.
    Https,
    /// Protocol value 0. Reachable only through a host override — the
    /// client's "spawned" dev mode, plain HTTP on port 6601 with
    /// every path rewritten to `/Spawned/WebGate<path>`.
    Http,
}

impl Scheme {
    /// The URL scheme, for rendering. A closed set of two literals.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Https => "https",
            Self::Http => "http",
        }
    }
}

impl fmt::Display for Scheme {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Scheme, host and path — the whole of what may be rendered about a request
/// target, and structurally incapable of holding the part that may not.
///
/// Borrowed rather than owned: it is built at the log site from a request
/// that is already in hand, lives for one span, and never becomes a struct
/// field.
///
/// # Example
///
/// ```
/// use eden_core::{Endpoint, Scheme};
///
/// let e = Endpoint::new(Scheme::Https, "webgate.ncplatform.net", "/users/login.xml");
/// assert_eq!(e.to_string(), "https://webgate.ncplatform.net/users/login.xml");
///
/// // Endpoint #6: the query carries the session id, so it is not here to
/// // render. Only its existence is recorded.
/// let e = Endpoint::with_elided_query(Scheme::Https, "account.arena.net", "/magic-token");
/// assert_eq!(e.to_string(), "https://account.arena.net/magic-token?…");
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Endpoint<'a> {
    scheme: Scheme,
    host: &'a str,
    path: &'a str,
    query_elided: bool,
}

impl<'a> Endpoint<'a> {
    /// A target with no query string. Five of Leg A's six endpoints.
    ///
    /// `path` must not contain `'?'` — the seam keeps the two separate
    /// and a `'?'` here would be a query smuggled
    /// through the one field that is rendered. Callers building a path from a
    /// closed set of literals satisfy this by construction; the invariant is
    /// asserted at the seam rather than enforced here, because a
    /// `Result`-returning constructor on a logging type would be a failure
    /// path inside a diagnostic.
    #[must_use]
    pub const fn new(scheme: Scheme, host: &'a str, path: &'a str) -> Self {
        Self {
            scheme,
            host,
            path,
            query_elided: false,
        }
    }

    /// A target whose query exists and is not renderable — endpoint #6.
    ///
    /// Renders the path followed by `?…`. The query itself never reaches this
    /// type: it crosses the seam as [`Opaque`](crate::Opaque) and has no
    /// rendering at all.
    #[must_use]
    pub const fn with_elided_query(scheme: Scheme, host: &'a str, path: &'a str) -> Self {
        Self {
            scheme,
            host,
            path,
            query_elided: true,
        }
    }

    /// The scheme.
    #[must_use]
    pub const fn scheme(&self) -> Scheme {
        self.scheme
    }

    /// The host name. Admissible on the diagnostics allow-list: one
    /// of two compile-time constants, or an operator-supplied override.
    #[must_use]
    pub const fn host(&self) -> &'a str {
        self.host
    }

    /// The path component, never the target.
    #[must_use]
    pub const fn path(&self) -> &'a str {
        self.path
    }
}

impl fmt::Display for Endpoint<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}://{}{}", self.scheme.as_str(), self.host, self.path)?;
        if self.query_elided {
            f.write_str("?…")?;
        }
        Ok(())
    }
}

// Same rendering for `?endpoint` as for `%endpoint`. Those are the only two
// routes a custom type has into a tracing field, so
// they must agree: a `Debug` that said more than `Display` would be a second
// surface nobody audits.
impl fmt::Debug for Endpoint<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

#[cfg(test)]
mod tests {
    use super::{Endpoint, Scheme};

    #[test]
    fn renders_scheme_host_and_path() {
        let e = Endpoint::new(
            Scheme::Https,
            "webgate.ncplatform.net",
            "/my_account/token.xml",
        );
        assert_eq!(
            e.to_string(),
            "https://webgate.ncplatform.net/my_account/token.xml"
        );
        assert_eq!(format!("{e:?}"), e.to_string());
    }

    #[test]
    fn a_query_is_recorded_as_existing_and_never_as_a_value() {
        // The client's account-site-link request logs a live session id in its target; this
        // type must not.
        let e = Endpoint::with_elided_query(Scheme::Https, "account.arena.net", "/magic-token");
        let rendered = e.to_string();

        assert_eq!(rendered, "https://account.arena.net/magic-token?…");
        assert!(!rendered.contains("session="));
        assert!(!rendered.contains("client_id"));
    }

    #[test]
    fn the_spawned_dev_mode_target_is_expressible() {
        // Host override => plain HTTP, port 6601, every path
        // rewritten. The port is `Origin`'s, not this type's -- this asserts
        // only that the scheme downgrade is renderable.
        let e = Endpoint::new(
            Scheme::Http,
            "localhost",
            "/Spawned/WebGate/users/login.xml",
        );
        assert_eq!(
            e.to_string(),
            "http://localhost/Spawned/WebGate/users/login.xml"
        );
    }
}
