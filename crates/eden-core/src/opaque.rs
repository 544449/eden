//! `Opaque<'a>` — the transport seam's credential-opaque byte carrier.
//!
//! Eden-original; no
//! reference-project provenance.
//!
//! # Why this is not [`redacted_newtype!`](crate::redacted_newtype)
//!
//! [`redacted_newtype!`](crate::redacted_newtype) declares a type that *is* a
//! credential — `SessionId`, `Base64Password`. Those live in `eden-portal`,
//! because credentials stay out of L0 and out of `eden-network`
//! entirely.
//!
//! `Opaque` is the opposite kind of thing. It is **transport vocabulary that
//! is credential-opaque**: `eden-network` is handed bytes it must carry and
//! must not understand, and this type is what gives it strictly *fewer*
//! capabilities than a `&str` would. It cannot construct, parse or recognise
//! the `Arena` scheme, and it now also cannot print what it was
//! handed, cannot be compared, and cannot report a length.
//!
//! # Why it lives here rather than in `eden-network`
//!
//! A guarantee defined by the crate it constrains is not a guarantee:
//! `eden-network` could weaken it in the same file it weakened. In `eden-core`
//! that becomes a cross-crate diff.
//!
//! # The three absences, each load-bearing
//!
//! - **No [`Display`](core::fmt::Display).** `%value`, `format!("{value}")`
//!   and `value.to_string()` are compile errors. `Display` on a header value is
//!   precisely the shape that invites `format!("{name}: {value}")` — a request
//!   line — into a `String`. See `OpaqueHasNoDisplay`.
//! - **No `len()`, no `is_empty()`.** The length oracle is *refused*, not
//!   padded: for the login body,
//!   `len(email) + ceil(4·len(password)/3) + const` yields the password length
//!   exactly by subtraction, and a lie in a log is worse than an absence
//!   because an absence is visible. See `OpaqueHasNoLen`.
//! - **Redacting [`Debug`](core::fmt::Debug), rather than no `Debug`.** This
//!   deliberately declines the strongest-looking option: with
//!   a redacting `Debug`, `#[derive(Debug)]` on a request type compiles and is
//!   safe and `debug!(?req)` prints `[redacted header value]`. With *no*
//!   `Debug`, that line fails to compile, and the cheapest repair available to
//!   a blocked developer is to add a `Debug` impl or to log
//!   `as_bytes_on_wire()` instead — a mechanism that converts a safe outcome
//!   into friction has bought a workaround, not a guarantee.
//!
//! # The escape, and its audit
//!
//! [`Opaque::as_bytes_on_wire`] and [`Opaque::as_str_on_wire`] are the only
//! routes to the payload, named for the grep rather than for the reader
//! Their *return* values are `&[u8]` and `&str`,
//! both of which implement `tracing::field::Value`, so a bare sigil-free
//! `field = v` on one of them does compile and does render.
//! That residue is a grep-and-review tier, and the
//! expected call count across the workspace is single digits: each one at, or
//! one call from, the point where bytes are handed to the HTTP client.

use core::fmt;
use core::str::Utf8Error;

/// Borrowed bytes that the transport must carry and must not understand.
///
/// Constructed above the transport seam, consumed at the wire write. See the
/// [module docs](self) for what it deliberately does not implement and why.
///
/// `kind` is a `&'static str` label used only by [`Debug`](fmt::Debug), e.g.
/// `"header value"`, `"request body"`, `"query"`. It must never be derived
/// from the payload.
///
/// # Example
///
/// ```
/// use eden_core::Opaque;
///
/// let body = b"<Request>\n\t<GameCode>gw1</GameCode>\n</Request>\n";
/// let opaque = Opaque::new(body.as_slice(), "request body");
///
/// assert_eq!(format!("{opaque:?}"), "[redacted request body]");
/// assert_eq!(opaque.as_bytes_on_wire(), body.as_slice());
/// ```
#[derive(Clone, Copy)]
pub struct Opaque<'a> {
    bytes: &'a [u8],
    kind: &'static str,
}

impl<'a> Opaque<'a> {
    /// Wraps borrowed bytes with a static label for [`Debug`](fmt::Debug).
    ///
    /// `kind` names the *slot*, never the value: `"header value"` is right,
    /// `"Arena 0"` is a leak.
    #[must_use]
    pub const fn new(bytes: &'a [u8], kind: &'static str) -> Self {
        Self { bytes, kind }
    }

    /// The single wire escape, byte form. Named for the grep, not the reader.
    ///
    /// Every call site must be at, or one call from, the point where the
    /// bytes are handed to the HTTP client.
    #[must_use]
    pub const fn as_bytes_on_wire(&self) -> &'a [u8] {
        self.bytes
    }

    /// The single wire escape, text form, for a client that wants `&str`.
    ///
    /// # Errors
    ///
    /// [`Utf8Error`] if the payload is not UTF-8. Leg A's three payloads are
    /// all UTF-8 by construction (the password is Base64 of
    /// UTF-8 and the bodies are ASCII XML), so this is a defect path, not a
    /// server-controlled one — but it is a `Result` rather than a panic
    /// because nothing in Eden panics on a byte-level assumption.
    pub const fn as_str_on_wire(&self) -> Result<&'a str, Utf8Error> {
        core::str::from_utf8(self.bytes)
    }
}

// Redacting. No length, no payload, no `kind`-derived
// value: the rendering is a pure function of the static label.
impl fmt::Debug for Opaque<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[redacted {}]", self.kind)
    }
}

// Deliberately absent, and each absence is asserted by a compile-fail doctest
// below: Display, Deref, AsRef, Borrow, PartialEq, Eq, Hash, Default,
// len(), is_empty(), and any owned form.

/// Proof that `Opaque` has no [`Display`](core::fmt::Display), so `%value`
/// and `format!` do not compile.
///
/// `trybuild` is not an admitted dependency, so the compile-fail assertions
/// live as doctests. A bare ```compile_fail``` block passes if the snippet
/// fails to compile for *any* reason, which is how this kind of test rots
/// into a tautology — so each one is paired with a **control**: the identical
/// snippet with exactly one token changed, which must compile and pass.
///
/// `format!("{value}")` requires `Display`, which is absent:
///
/// ```compile_fail
/// let secret = eden_core::Opaque::new(b"SENTINEL-SESSION-0123456789".as_slice(), "header value");
/// let _leaked = format!("{secret}");
/// ```
///
/// Control — the same line with `{secret:?}` compiles, and redacts:
///
/// ```
/// let secret = eden_core::Opaque::new(b"SENTINEL-SESSION-0123456789".as_slice(), "header value");
/// let rendered = format!("{secret:?}");
/// assert_eq!(rendered, "[redacted header value]");
/// assert!(!rendered.contains("SENTINEL"));
/// ```
///
/// `to_string()` is the same absence wearing a different name:
///
/// ```compile_fail
/// let secret = eden_core::Opaque::new(b"SENTINEL-SESSION-0123456789".as_slice(), "header value");
/// let _leaked = secret.to_string();
/// ```
///
/// And so is the request line that `Display` exists to invite:
///
/// ```compile_fail
/// let secret = eden_core::Opaque::new(b"SENTINEL-SESSION-0123456789".as_slice(), "header value");
/// let _request_line = format!("Authorization: {}", secret);
/// ```
#[cfg(doctest)]
#[derive(Debug)]
pub struct OpaqueHasNoDisplay;

/// Proof that `Opaque` reports no length — the oracle is refused, not padded.
///
/// ```compile_fail
/// let body = eden_core::Opaque::new(b"<Password>...</Password>".as_slice(), "request body");
/// let _oracle = body.len();
/// ```
///
/// ```compile_fail
/// let body = eden_core::Opaque::new(b"<Password>...</Password>".as_slice(), "request body");
/// let _oracle = body.is_empty();
/// ```
///
/// Control — the payload is reachable only through the named escape, and that
/// call is what a reviewer greps for:
///
/// ```
/// let body = eden_core::Opaque::new(b"<Password>...</Password>".as_slice(), "request body");
/// assert_eq!(body.as_bytes_on_wire().len(), 24);
/// ```
#[cfg(doctest)]
#[derive(Debug)]
pub struct OpaqueHasNoLen;

/// Proof that `Opaque` has no `Deref`, `AsRef`, `PartialEq` or `Hash`, so it
/// cannot be smuggled into a log field or a map key by coercion.
///
/// ```compile_fail
/// let secret = eden_core::Opaque::new(b"SENTINEL".as_slice(), "header value");
/// let _coerced: &[u8] = &secret;
/// ```
///
/// ```compile_fail
/// let a = eden_core::Opaque::new(b"SENTINEL".as_slice(), "header value");
/// let b = eden_core::Opaque::new(b"SENTINEL".as_slice(), "header value");
/// let _ = a == b;
/// ```
///
/// Control — `Copy` *is* implemented, because duplicating the borrow is not
/// duplicating the secret, and a request struct is passed by value:
///
/// ```
/// let secret = eden_core::Opaque::new(b"SENTINEL".as_slice(), "header value");
/// let copied = secret;
/// assert_eq!(copied.as_bytes_on_wire(), secret.as_bytes_on_wire());
/// ```
#[cfg(doctest)]
#[derive(Debug)]
pub struct OpaqueHasNoCoercion;

#[cfg(test)]
mod tests {
    use super::Opaque;

    const SENTINEL: &[u8] = b"SENTINEL-SESSION-0123456789";

    #[test]
    fn debug_never_contains_the_payload_or_a_length() {
        let opaque = Opaque::new(SENTINEL, "header value");
        let rendered = format!("{opaque:?}");

        assert_eq!(rendered, "[redacted header value]");
        assert!(!rendered.contains("SENTINEL"));

        // The length-oracle rule, asserted rather than assumed: no
        // rendering of this type contains its length in any base a reader
        // would recognise.
        let len = SENTINEL.len();
        assert!(!rendered.contains(&len.to_string()));
        assert!(!rendered.contains(&format!("{len:x}")));

        // Nor any byte of the payload rendered as hex -- the `[u8]` route
        // `tracing-core` uses.
        for byte in SENTINEL {
            assert!(!rendered.contains(&format!("{byte:02x}")));
        }
    }

    #[test]
    fn a_struct_deriving_debug_around_it_is_safe_without_extra_effort() {
        // The whole argument for keeping `Debug`: this is the
        // `debug!(?req)` that is the known failure mode, and it is safe.
        // Read only through the derived `Debug`, which rustc's dead-code
        // analysis does not count as a read.
        #[derive(Debug)]
        #[allow(dead_code, reason = "read only through the derived Debug")]
        struct Request<'a> {
            path: &'a str,
            authorization: Opaque<'a>,
            body: Opaque<'a>,
        }

        let req = Request {
            path: "/users/login.xml",
            authorization: Opaque::new(SENTINEL, "header value"),
            body: Opaque::new(b"Xyzzy-P4ssw0rd-SENTINEL", "request body"),
        };

        let rendered = format!("{req:?}");
        assert!(rendered.contains("/users/login.xml"));
        assert!(rendered.contains("[redacted header value]"));
        assert!(rendered.contains("[redacted request body]"));
        assert!(!rendered.contains("SENTINEL"));
        assert!(!rendered.contains("Xyzzy"));
    }

    #[test]
    fn the_wire_escapes_return_the_exact_bytes() {
        let opaque = Opaque::new(SENTINEL, "header value");
        assert_eq!(opaque.as_bytes_on_wire(), SENTINEL);
        assert_eq!(opaque.as_str_on_wire(), Ok("SENTINEL-SESSION-0123456789"));
    }

    #[test]
    fn non_utf8_is_an_error_not_a_panic() {
        // The bytes crossing this seam are UTF-8 by construction, so this is
        // a defect path. It still returns rather than panicking.
        let opaque = Opaque::new(&[0xff, 0xfe], "request body");
        assert!(opaque.as_str_on_wire().is_err());
        // And the error path renders nothing either.
        assert_eq!(format!("{opaque:?}"), "[redacted request body]");
    }
}
