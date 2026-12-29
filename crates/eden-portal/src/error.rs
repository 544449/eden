//! Leg A's error surface: one code, one cause, and nothing invented.
//!
//! It keeps two error spaces apart, implements the portal code table, records
//! what Eden deliberately refuses to distinguish, and follows the redaction
//! rule.
//!
//! # This module writes no user-facing string
//!
//! The user-facing strings live with the presentation, and the boundary is
//! here: a variant's `Display` is a **developer**
//! message — terse, never a headline, never advice — and the user-facing text
//! is looked up from [`Classify::code`] by whatever renders it. Eden has no
//! presentation layer yet; when it gets one, it holds the strings and no
//! string is written here.
//!
//! # One code, one cause
//!
//! Eden classifies at the point of failure and knows which actually happened.
//! What Eden must not do is invent meaning for the half of the space it does
//! not own: the `<Error code server module line>` quad is the *server's*,
//! echoed and never interpreted.
//!
//! # Two overloads recorded rather than smuggled
//!
//! The code table has no row for two causes Leg A can produce. Both are carried
//! as a **field on the nearest correct variant** rather than as a second
//! variant sharing a code, so "one code, one cause" survives literally and the
//! extra detail is still in the log:
//!
//! - **The operation-level budget elapsing** (60 s)
//!   rather than the per-request one (10 s). Both are `EDEN-1303`;
//!   [`DeadlineScope`] says which, and the two want different wording, since
//!   the `EDEN-1303` user string names ten seconds.
//! - **The connection failing mid-exchange** rather than never being
//!   established. Both are `EDEN-1301`; [`UnreachableCause`] says which.
//!
//! Both are left to the presentation rather than resolved here.

use core::time::Duration;

use eden_core::error::{Category, Classify, Retry};
use eden_network::http::{NetworkError, TimeoutPhase};

use crate::endpoint::Endpoint;

/// The suggested delay before an automatic retry.
///
/// Eden's own choice. The number is the first step of [`crate::flow`]'s backoff
/// schedule, restated here so a caller that retries on its own uses the same
/// one.
pub const RETRY_BACKOFF_BASE: Duration = Duration::from_secs(2);

/// The delay the user-facing string names for a 5xx: "Trying again in 30
/// seconds."
pub const SERVICE_ERROR_BACKOFF: Duration = Duration::from_secs(30);

/// The delay the user-facing string names for a 429: "Waiting 60 seconds
/// before trying again."
///
/// **Eden cannot read `Retry-After`**: no headers come back across the
/// transport seam, so the header does not exist above it. This constant is the
/// substitute, and it is the number the user-facing string already promises.
// Seconds on purpose: the user string states this as 60 seconds; `from_mins(1)` would make a grep for the documented number fail.
pub const RATE_LIMIT_BACKOFF: Duration = Duration::from_secs(60);

/// The server's own four numbers, echoed and never interpreted.
///
/// Four `u16`s, from the `code`, `server`, `module` and `line` attributes of an
/// `<Error …/>` element.
///
/// On the diagnostics allow-list: all four are safe to show and to
/// log. `ErrInfo` is therefore an ordinary `Debug` type, not a redacted one —
/// one of the types that get **no** wrapper,
/// because wrapping it would be cargo-cult.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ErrInfo {
    /// The `code` attribute. Not a discriminated union, which is why Eden
    /// assigns its own code from what
    /// it observed locally and carries this only as data.
    pub code: u16,
    /// The `server` attribute.
    pub server: u16,
    /// The `module` attribute.
    pub module: u16,
    /// The `line` attribute.
    pub line: u16,
}

/// The server code that marks a distinguished rejection.
pub const SERVER_CODE_DISTINGUISHED_REJECTION: u16 = 42;

/// Which second factor the account uses.
///
/// The six methods, by name and number.
///
/// The *name* is on the diagnostics allow-list and may be used to
/// **select** a prompt string (the per-method table); it is never
/// interpolated into one. A name outside the table is server-controlled text
/// and is `EDEN-6201`, not a prompt.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum AuthType {
    /// 0. Not a prompt — proceed.
    None,
    /// 1. A code by text message.
    Sms,
    /// 2. Approve on the phone, then enter the code it shows.
    Smartphone,
    /// 3. A hardware security token.
    Vasco,
    /// 4. A code sent to the account's email address.
    Email,
    /// 5. An authenticator app.
    Totp,
}

impl AuthType {
    /// The table's own name, as it appears in `<AuthType>`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Sms => "SMS",
            Self::Smartphone => "Smartphone",
            Self::Vasco => "Vasco",
            Self::Email => "Email",
            Self::Totp => "Totp",
        }
    }

    /// Matches a returned string against the six-entry table.
    ///
    /// Exact, case-sensitive, and closed: `None` for anything else, so the
    /// caller produces `EDEN-6201` rather than a prompt for a method Eden
    /// cannot name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        [
            Self::None,
            Self::Sms,
            Self::Smartphone,
            Self::Vasco,
            Self::Email,
            Self::Totp,
        ]
        .into_iter()
        .find(|candidate| candidate.as_str() == name)
    }
}

impl core::fmt::Display for AuthType {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Which deadline elapsed. Both are `EDEN-1303`; see the module docs.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum DeadlineScope {
    /// The per-request budget — 10 s (a policy choice).
    Request,
    /// The operation-level budget — 60 s, held by this crate and chosen to
    /// **bind**: five 10 s attempts plus backoff exhaust it, so the
    /// `min(per_request, remaining_operation)` is load-bearing rather than
    /// decorative.
    Operation,
}

impl core::fmt::Display for DeadlineScope {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::Request => "request",
            Self::Operation => "operation",
        })
    }
}

/// Why the portal host could not be reached. All are `EDEN-1301`; see the
/// module docs.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum UnreachableCause {
    /// DNS failure, no route, or the connection was refused.
    Connect,
    /// A resolve or connect timeout. A **connect** timeout is `EDEN-1301`, not
    /// `EDEN-1303`: flattening them loses the one distinction that tells a user
    /// "we never reached the service" from "the service is slow".
    ConnectTimeout,
    /// The connection failed after it was established. The code table
    /// has no row for this on the portal leg; the nearest correct code
    /// is `EDEN-1301` and the difference is recorded here.
    LostMidRequest,
}

impl core::fmt::Display for UnreachableCause {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::Connect => "connect",
            Self::ConnectTimeout => "connect timeout",
            Self::LostMidRequest => "lost mid-request",
        })
    }
}

/// Everything Leg A can fail with.
///
/// Every variant carries the endpoint **identity**, never a target: a value
/// that cannot carry a runtime payload cannot carry a session id. No variant
/// has a `#[source]`, no variant holds a `String`, and no variant holds a URL
/// type.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PortalError {
    /// `EDEN-1301`. Eden never reached the service.
    #[error("{endpoint}: could not reach the portal host ({cause})")]
    Unreachable {
        /// Which step.
        endpoint: Endpoint,
        /// Which of the three shapes; see [`UnreachableCause`].
        cause: UnreachableCause,
    },

    /// `EDEN-1302`. The TLS handshake failed.
    ///
    /// Not retried automatically: its real causes are a TLS-inspecting proxy,
    /// a TLS-inspecting antivirus, or a system clock wrong by months, and none
    /// of the three resolves itself. Automatic retry would hide the cause
    /// behind five identical failures.
    #[error("{endpoint}: the TLS handshake failed")]
    TlsFailed {
        /// Which step.
        endpoint: Endpoint,
    },

    /// `EDEN-1303`. One of Eden's own deadlines elapsed.
    ///
    /// Eden puts one overall deadline on each request. The 10 s **value** is a
    /// policy choice and this crate does not pretend otherwise.
    #[error("{endpoint}: the {scope} deadline elapsed during {phase}")]
    DeadlineElapsed {
        /// Which step.
        endpoint: Endpoint,
        /// Request or operation; see [`DeadlineScope`].
        scope: DeadlineScope,
        /// Which phase, where the transport could attribute one. On
        /// the logging allow-list as `net.phase`.
        phase: TimeoutPhase,
    },

    /// `EDEN-1304`. The service answered 5xx.
    #[error("{endpoint}: the portal host answered HTTP {status}")]
    ServiceError {
        /// Which step.
        endpoint: Endpoint,
        /// The status, verbatim.
        status: u16,
    },

    /// `EDEN-1305`. The service answered 429.
    ///
    /// Distinguished by HTTP semantics, not a guess about portal
    /// semantics. The message must say only that the
    /// service asked us to wait, **never** "too many sign-in attempts", which
    /// would be a claim about the publisher's rate-limit policy that nothing
    /// supports.
    #[error("{endpoint}: the portal host is rate limiting")]
    RateLimited {
        /// Which step.
        endpoint: Endpoint,
        /// The body's `<Error>` when it carried one.
        info: Option<ErrInfo>,
    },

    /// `EDEN-3201`. A 4xx on a credential step, carrying a parsed `<Error>`.
    ///
    /// "Wrong password" is **not** a message
    /// Eden may produce. All of bad password, no such login name, account
    /// locked, account banned, session expired and account-needs-migration
    /// plausibly arrive here, and nothing distinguishes them. There is a
    /// second, independent reason not to split even if the evidence later
    /// allows it — the account-enumeration rule — and both must fall before
    /// this changes.
    #[error("{endpoint}: the portal refused the sign-in (server code {})", info.code)]
    Refused {
        /// Which step.
        endpoint: Endpoint,
        /// The server's four numbers, echoed.
        info: ErrInfo,
    },

    /// `EDEN-3202`. A 4xx with no `<Error>` element to read.
    #[error("{endpoint}: the portal refused the sign-in (HTTP {status}, no detail)")]
    RefusedWithoutDetail {
        /// Which step.
        endpoint: Endpoint,
        /// The status, verbatim.
        status: u16,
    },

    /// `EDEN-3203`. An `<Error>` carrying server code 42.
    ///
    /// A **distinct code with identical user-facing text**. 42 is a
    /// distinguished rejection, but *what* it means is not known.
    /// A distinct code lets a support thread match it; distinct *text* would be
    /// an invention.
    #[error("{endpoint}: the portal refused the sign-in with server code 42")]
    RefusedDistinguished {
        /// Which step.
        endpoint: Endpoint,
        /// The server's four numbers, echoed.
        info: ErrInfo,
    },

    /// `EDEN-3205`. The second factor was rejected.
    ///
    /// Eden must **not** show an attempts-remaining count: the portal gives
    /// no value for one.
    #[error("login.upgrade: the portal rejected the second-factor code")]
    SecondFactorRejected {
        /// The server's four numbers where an `<Error>` was present.
        info: Option<ErrInfo>,
    },

    /// `EDEN-3206`. Zero `gw1` aliases, no server error.
    #[error("account.list: no gw1 account is linked to this portal account")]
    NoGameAccount,

    /// `EDEN-3207`. Zero `gw1` aliases **and** a server error.
    ///
    /// Shares 3206's user-facing text and differs only in
    /// carrying the server's numbers.
    #[error("account.list: no gw1 account is linked, and the portal reported an error")]
    NoGameAccountWithServerError {
        /// The server's four numbers, echoed.
        info: ErrInfo,
    },

    /// `EDEN-3208`. More than one `gw1` alias.
    ///
    /// **In Eden this is not normally an error**: Eden
    /// presents a chooser.
    /// It exists as an error for the caller that has no chooser to present, and
    /// only the *count* is ever rendered — the aliases are identifiers.
    #[error("account.list: {count} gw1 accounts are linked; one must be chosen")]
    MultipleGameAccounts {
        /// How many. On the diagnostics allow-list; the alias
        /// strings are not.
        count: u32,
    },

    /// `EDEN-3210`. An `<Error>` on a step where Eden has no first-class
    /// message.
    ///
    /// The fallback the portal's error path needs: it says exactly what
    /// happened, names the code, and gives an action.
    #[error("{endpoint}: the portal reported server code {} on a step with no first-class message", info.code)]
    UnrecognisedServerCode {
        /// Which step.
        endpoint: Endpoint,
        /// The server's four numbers, echoed.
        info: ErrInfo,
    },

    /// `EDEN-3211`. The account-site-link request (endpoint #6) failed.
    ///
    /// The failure is reportable; the success value is not.
    /// The details block is exactly
    /// `magic.token`, `account.arena.net`, the HTTP status if there was one,
    /// the code and the attempt counter — nothing else.
    #[error("magic.token: could not obtain an account-site link")]
    AccountSiteLinkFailed {
        /// The status, where there was one.
        status: Option<u16>,
    },

    /// `EDEN-5203`. The transport refused to dial: the host is not loopback
    /// and no user-minted live-dial permit was lent to it.
    /// Nothing was sent.
    ///
    /// `Environment`, not `Network`: the connection is fine and retrying
    /// cannot help — the run was started without the user's permit.
    #[error(
        "{endpoint}: the transport refused to dial a non-loopback host without a live-dial permit"
    )]
    DialRefused {
        /// Which step.
        endpoint: Endpoint,
    },

    /// `EDEN-6201`. The response parsed but a required element is missing or
    /// malformed.
    ///
    /// `what` is `&'static str` from a closed set of literals, which is the
    /// whole mechanism: a `&'static str` **cannot** carry a runtime payload,
    /// so "never quote the response body" is structurally true rather than
    /// remembered.
    #[error("{endpoint}: the portal's reply was missing or malformed ({what})")]
    MalformedResponse {
        /// Which step.
        endpoint: Endpoint,
        /// What was wrong, from a closed set.
        what: &'static str,
    },

    /// `EDEN-6202`. HTTP 404.
    ///
    /// `Protocol`, not `Network`: a 404 on one of six hard-coded paths means
    /// Eden asked for something this portal does not serve. That is Eden being
    /// wrong or the publisher having changed the API — never the user's connection.
    #[error("{endpoint}: the portal host does not serve this endpoint (HTTP 404)")]
    EndpointNotFound {
        /// Which step.
        endpoint: Endpoint,
    },

    /// `EDEN-6203`. An operation was requested out of order.
    ///
    /// Covers an operation requested with no session for endpoints #3, #4
    /// and #5. **In Eden the concurrent case is unreachable rather than
    /// handled** — `PortalClient`'s operations take `&mut self`, so a second
    /// in-flight operation does not typecheck: the slot is a type, not a
    /// convention, held by the borrow checker. What remains reachable is a
    /// caller submitting a second factor that was never asked for, or acting
    /// with no session — both Eden defects, and this code exists so that
    /// reaching one is diagnosable as the defect it is. It has **no user-facing
    /// text**; if it is ever rendered, that is the bug.
    #[error("{what}")]
    OperationOutOfOrder {
        /// What was attempted, from a closed set of literals.
        what: &'static str,
    },
}

impl PortalError {
    /// Classifies a transport failure that produced no response at all.
    ///
    /// A hand-written `match`, never `#[from]`: keeping the foreign value in
    /// `source()` is how `%err` comes to print a request URL.
    ///
    /// [`NetworkError::Status`] is the one variant that cannot arrive here in
    /// practice — the transport returns a status inside `Ok` so that the
    /// portal can read a 4xx's `<Error>` body — so it maps to whatever the
    /// status-based classifier would have said, and the mapping is written
    /// out rather than left as a wildcard.
    #[must_use]
    pub fn from_transport(endpoint: Endpoint, err: NetworkError) -> Self {
        match err {
            NetworkError::Connect => Self::Unreachable {
                endpoint,
                cause: UnreachableCause::Connect,
            },
            NetworkError::Tls => Self::TlsFailed { endpoint },
            NetworkError::Timeout {
                phase: phase @ (TimeoutPhase::Resolve | TimeoutPhase::Connect),
            } => {
                // A connect timeout is EDEN-1301. `phase` is dropped because
                // `UnreachableCause` is what 1301 records.
                let _ = phase;
                Self::Unreachable {
                    endpoint,
                    cause: UnreachableCause::ConnectTimeout,
                }
            }
            NetworkError::Timeout { phase } => Self::DeadlineElapsed {
                endpoint,
                scope: DeadlineScope::Request,
                phase,
            },
            NetworkError::Io => Self::Unreachable {
                endpoint,
                cause: UnreachableCause::LostMidRequest,
            },
            NetworkError::Status(status) => Self::from_status(endpoint, status, None),
            // Eden set the ceiling, so exceeding it is a statement about the
            // server's reply, not about Eden's connection: a portal answering
            // 64 KiB of XML to `/session/create.xml` is not answering the
            // protocol Eden implements.
            NetworkError::BodyTooLarge { .. } => Self::MalformedResponse {
                endpoint,
                what: "the reply exceeded the response ceiling",
            },
            NetworkError::DialRefused => Self::DialRefused { endpoint },
            // `NetworkError` is `#[non_exhaustive]` because it is Eden's
            // vocabulary over a client crate's failures and a client that
            // grows one should not be a breaking change. A variant this crate
            // has never heard of is a fact about Eden's own transport, so it
            // is `Protocol`, and it must not be flattened into a `Network`
            // cause that would send the user to check their connection.
            _ => Self::MalformedResponse {
                endpoint,
                what: "the transport reported a failure this build cannot classify",
            },
        }
    }

    /// Classifies a completed exchange whose status was not 2xx.
    ///
    /// `info` is the `<Error>` element where the body carried one. The 4xx
    /// split is Eden's reading of the code table's two overlapping
    /// rows — `EDEN-3201` ("HTTP 4xx **with** a parsed `<Error>`") and
    /// `EDEN-3210` ("an `<Error>` code Eden has no first-class message for"):
    /// 3201's user-facing text is *"check your email address and password"*,
    /// which is only correct advice on a step where the user supplied
    /// credentials. So the credential steps take 3201 and the rest take 3210.
    #[must_use]
    pub fn from_status(endpoint: Endpoint, status: u16, info: Option<ErrInfo>) -> Self {
        if endpoint == Endpoint::MagicToken {
            return Self::AccountSiteLinkFailed {
                status: Some(status),
            };
        }
        match status {
            404 => Self::EndpointNotFound { endpoint },
            429 => Self::RateLimited { endpoint, info },
            500..=599 => Self::ServiceError { endpoint, status },
            400..=499 => Self::from_error_element(endpoint, status, info),
            // A 1xx or 3xx reaching here means the transport handed up a
            // status it could not act on -- redirects are not followed --
            // and Eden has no contract for one.
            _ => Self::MalformedResponse {
                endpoint,
                what: "the portal answered with an unexpected status",
            },
        }
    }

    /// The 4xx fan-out, split out because [`Self::from_status`] is already
    /// carrying one decision.
    ///
    /// Also reachable from a **2xx** body that carries an `<Error>` element:
    /// Eden assigns its own code from what it
    /// observed locally, but it must still notice an `<Error>` that arrives
    /// with a success status.
    pub(crate) fn from_error_element(
        endpoint: Endpoint,
        status: u16,
        info: Option<ErrInfo>,
    ) -> Self {
        let Some(info) = info else {
            // 3205 is any 4xx on `upgrade_login.xml`, with or without a body:
            // the code names the step. It is not a different recovery from
            // 3202's: after any rejected code the second-factor dialog closes,
            // the login's error box shows, and the user signs in
            // again.
            if endpoint == Endpoint::LoginUpgrade {
                return Self::SecondFactorRejected { info: None };
            }
            return Self::RefusedWithoutDetail { endpoint, status };
        };
        if info.code == SERVER_CODE_DISTINGUISHED_REJECTION {
            return Self::RefusedDistinguished { endpoint, info };
        }
        match endpoint {
            Endpoint::LoginUpgrade => Self::SecondFactorRejected { info: Some(info) },
            Endpoint::UsersLogin => Self::Refused { endpoint, info },
            _ => Self::UnrecognisedServerCode { endpoint, info },
        }
    }
}

impl Classify for PortalError {
    fn code(&self) -> &'static str {
        match self {
            Self::Unreachable { .. } => "EDEN-1301",
            Self::TlsFailed { .. } => "EDEN-1302",
            Self::DeadlineElapsed { .. } => "EDEN-1303",
            Self::ServiceError { .. } => "EDEN-1304",
            Self::RateLimited { .. } => "EDEN-1305",
            Self::Refused { .. } => "EDEN-3201",
            Self::RefusedWithoutDetail { .. } => "EDEN-3202",
            Self::RefusedDistinguished { .. } => "EDEN-3203",
            // EDEN-3204 is `<AuthType>` other than `None`, which is not an
            // error: it is `blocked_on: SupplySecondFactor`. See
            // `crate::flow::Blocked`.
            Self::SecondFactorRejected { .. } => "EDEN-3205",
            Self::NoGameAccount => "EDEN-3206",
            Self::NoGameAccountWithServerError { .. } => "EDEN-3207",
            Self::MultipleGameAccounts { .. } => "EDEN-3208",
            // EDEN-3209 is deliberately unallocated: the code table
            // has no row for it. One code, one cause, forever -- so it is
            // left unused rather than filled in.
            Self::UnrecognisedServerCode { .. } => "EDEN-3210",
            Self::AccountSiteLinkFailed { .. } => "EDEN-3211",
            Self::DialRefused { .. } => "EDEN-5203",
            Self::MalformedResponse { .. } => "EDEN-6201",
            Self::EndpointNotFound { .. } => "EDEN-6202",
            Self::OperationOutOfOrder { .. } => "EDEN-6203",
        }
    }

    fn category(&self) -> Category {
        match self {
            // "The internet is being flaky."
            Self::Unreachable { .. }
            | Self::TlsFailed { .. }
            | Self::DeadlineElapsed { .. }
            | Self::ServiceError { .. }
            | Self::RateLimited { .. } => Category::Network,
            // "Something about my account." Leg A adds no categories, and
            // `Environment` never appears -- nothing on the portal leg depends on
            // the build id or the local install.
            Self::Refused { .. }
            | Self::RefusedWithoutDetail { .. }
            | Self::RefusedDistinguished { .. }
            | Self::SecondFactorRejected { .. }
            | Self::NoGameAccount
            | Self::NoGameAccountWithServerError { .. }
            | Self::MultipleGameAccounts { .. }
            | Self::UnrecognisedServerCode { .. }
            | Self::AccountSiteLinkFailed { .. } => Category::Auth,
            // "Something about my setup": the run lacks the user's permit.
            Self::DialRefused { .. } => Category::Environment,
            // "Eden is broken."
            Self::MalformedResponse { .. }
            | Self::EndpointNotFound { .. }
            | Self::OperationOutOfOrder { .. } => Category::Protocol,
        }
    }

    fn retry(&self) -> Retry {
        match self {
            Self::Unreachable { .. } | Self::DeadlineElapsed { .. } => Retry::Automatic {
                after: RETRY_BACKOFF_BASE,
            },
            Self::ServiceError { .. } => Retry::Automatic {
                after: SERVICE_ERROR_BACKOFF,
            },
            Self::RateLimited { .. } => Retry::Automatic {
                after: RATE_LIMIT_BACKOFF,
            },
            // Every `AfterUserAction` failure. They differ in *which* action --
            // re-enter credentials, supply a second factor, link an account on
            // the website, retry -- and that distinction lives in the client
            // state's `blocked_on`, not in this three-value enum.
            Self::TlsFailed { .. }
            | Self::Refused { .. }
            | Self::RefusedWithoutDetail { .. }
            | Self::RefusedDistinguished { .. }
            | Self::SecondFactorRejected { .. }
            | Self::NoGameAccount
            | Self::NoGameAccountWithServerError { .. }
            | Self::MultipleGameAccounts { .. }
            | Self::UnrecognisedServerCode { .. }
            | Self::AccountSiteLinkFailed { .. }
            | Self::DialRefused { .. }
            | Self::MalformedResponse { .. } => Retry::AfterUserAction,
            Self::EndpointNotFound { .. } | Self::OperationOutOfOrder { .. } => Retry::Never,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AuthType, DeadlineScope, ErrInfo, PortalError, UnreachableCause};
    use crate::endpoint::{ALL_ENDPOINTS, Endpoint};
    use eden_core::error::{Category, Classify, Retry};
    use eden_network::http::{NetworkError, TimeoutPhase};

    fn every_variant() -> Vec<PortalError> {
        vec![
            PortalError::Unreachable {
                endpoint: Endpoint::SessionCreate,
                cause: UnreachableCause::Connect,
            },
            PortalError::TlsFailed {
                endpoint: Endpoint::SessionCreate,
            },
            PortalError::DeadlineElapsed {
                endpoint: Endpoint::UsersLogin,
                scope: DeadlineScope::Operation,
                phase: TimeoutPhase::ReceiveHeaders,
            },
            PortalError::ServiceError {
                endpoint: Endpoint::UsersLogin,
                status: 503,
            },
            PortalError::RateLimited {
                endpoint: Endpoint::UsersLogin,
                info: None,
            },
            PortalError::Refused {
                endpoint: Endpoint::UsersLogin,
                info: ErrInfo {
                    code: 243,
                    ..ErrInfo::default()
                },
            },
            PortalError::RefusedWithoutDetail {
                endpoint: Endpoint::UsersLogin,
                status: 401,
            },
            PortalError::RefusedDistinguished {
                endpoint: Endpoint::UsersLogin,
                info: ErrInfo {
                    code: 42,
                    ..ErrInfo::default()
                },
            },
            PortalError::SecondFactorRejected { info: None },
            PortalError::NoGameAccount,
            PortalError::NoGameAccountWithServerError {
                info: ErrInfo::default(),
            },
            PortalError::MultipleGameAccounts { count: 3 },
            PortalError::UnrecognisedServerCode {
                endpoint: Endpoint::AccountToken,
                info: ErrInfo {
                    code: 61,
                    ..ErrInfo::default()
                },
            },
            PortalError::AccountSiteLinkFailed { status: Some(500) },
            PortalError::DialRefused {
                endpoint: Endpoint::SessionCreate,
            },
            PortalError::MalformedResponse {
                endpoint: Endpoint::UsersLogin,
                what: "missing <UserId> element",
            },
            PortalError::EndpointNotFound {
                endpoint: Endpoint::AccountList,
            },
            PortalError::OperationOutOfOrder {
                what: "no second factor was requested",
            },
        ]
    }

    #[test]
    fn every_variant_has_a_distinct_code() {
        // One code, one cause. The two overloads this
        // module documents are carried as *fields*, precisely so that this
        // assertion stays literal rather than acquiring an exception list.
        let all = every_variant();
        let mut codes: Vec<&str> = all.iter().map(Classify::code).collect();
        let count = codes.len();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), count, "two variants share a code");
    }

    #[test]
    fn the_codes_are_exactly_the_listed_table() {
        // Minus 3204 and 3208-as-a-prompt, which are `blocked_on` values
        // rather than failures, and minus 3209, which has no row.
        let mut codes: Vec<&str> = every_variant().iter().map(Classify::code).collect();
        codes.sort_unstable();
        assert_eq!(
            codes,
            vec![
                "EDEN-1301",
                "EDEN-1302",
                "EDEN-1303",
                "EDEN-1304",
                "EDEN-1305",
                "EDEN-3201",
                "EDEN-3202",
                "EDEN-3203",
                "EDEN-3205",
                "EDEN-3206",
                "EDEN-3207",
                "EDEN-3208",
                "EDEN-3210",
                "EDEN-3211",
                "EDEN-5203",
                "EDEN-6201",
                "EDEN-6202",
                "EDEN-6203",
            ]
        );
    }

    #[test]
    fn no_rendering_of_any_variant_carries_a_target_or_a_credential() {
        // The sentinel test. The endpoint identity is admissible; a path is not.
        for err in every_variant() {
            for rendered in [err.to_string(), format!("{err:?}")] {
                assert!(!rendered.contains(".xml"), "{rendered}");
                assert!(!rendered.contains("magic-token"), "{rendered}");
                assert!(!rendered.contains("://"), "{rendered}");
                assert!(!rendered.contains("SENTINEL"), "{rendered}");
                assert!(!rendered.contains("Arena "), "{rendered}");
                assert!(!rendered.contains("webgate"), "{rendered}");
            }
            assert!(std::error::Error::source(&err).is_none());
        }
    }

    #[test]
    fn a_404_is_protocol_and_never_retried() {
        let err = PortalError::from_status(Endpoint::AccountList, 404, None);
        assert_eq!(err.code(), "EDEN-6202");
        assert_eq!(err.category(), Category::Protocol);
        assert_eq!(err.retry(), Retry::Never);
    }

    #[test]
    fn a_connect_timeout_is_1301_and_a_receive_timeout_is_1303() {
        // The distinction a design must not flatten: "we never reached the service" vs "the service is slow".
        let connect = PortalError::from_transport(
            Endpoint::SessionCreate,
            NetworkError::Timeout {
                phase: TimeoutPhase::Connect,
            },
        );
        assert_eq!(connect.code(), "EDEN-1301");

        let receive = PortalError::from_transport(
            Endpoint::SessionCreate,
            NetworkError::Timeout {
                phase: TimeoutPhase::ReceiveHeaders,
            },
        );
        assert_eq!(receive.code(), "EDEN-1303");
    }

    #[test]
    fn server_code_42_gets_its_own_code_on_every_credential_step() {
        let info = ErrInfo {
            code: 42,
            server: 1,
            module: 2,
            line: 3,
        };
        for endpoint in [Endpoint::UsersLogin, Endpoint::LoginUpgrade] {
            let err = PortalError::from_status(endpoint, 400, Some(info));
            assert_eq!(err.code(), "EDEN-3203", "{endpoint}");
        }
    }

    #[test]
    fn a_4xx_splits_by_step_and_by_whether_an_error_element_was_parsed() {
        let info = ErrInfo {
            code: 61,
            ..ErrInfo::default()
        };
        assert_eq!(
            PortalError::from_status(Endpoint::UsersLogin, 401, Some(info)).code(),
            "EDEN-3201"
        );
        assert_eq!(
            PortalError::from_status(Endpoint::UsersLogin, 401, None).code(),
            "EDEN-3202"
        );
        assert_eq!(
            PortalError::from_status(Endpoint::LoginUpgrade, 401, Some(info)).code(),
            "EDEN-3205"
        );
        assert_eq!(
            PortalError::from_status(Endpoint::AccountToken, 401, Some(info)).code(),
            "EDEN-3210"
        );
    }

    #[test]
    fn endpoint_six_always_reports_as_3211() {
        // the failure is reportable, the success value is not -- and
        // the details block is the identity, the host, the status, the code
        // and the attempt counter, nothing else.
        for status in [400u16, 404, 429, 500] {
            let err = PortalError::from_status(Endpoint::MagicToken, status, None);
            assert_eq!(err.code(), "EDEN-3211", "status {status}");
        }
    }

    #[test]
    fn the_auth_type_table_is_the_six_client_entries() {
        let expected = [
            ("None", AuthType::None),
            ("SMS", AuthType::Sms),
            ("Smartphone", AuthType::Smartphone),
            ("Vasco", AuthType::Vasco),
            ("Email", AuthType::Email),
            ("Totp", AuthType::Totp),
        ];
        for (name, value) in expected {
            assert_eq!(AuthType::from_name(name), Some(value));
            assert_eq!(value.as_str(), name);
        }
        // Anything else is server-controlled text and must not become a
        // prompt.
        assert_eq!(AuthType::from_name("totp"), None);
        assert_eq!(AuthType::from_name(""), None);
        assert_eq!(AuthType::from_name("<script>"), None);
    }

    #[test]
    fn every_endpoint_can_produce_a_classified_failure() {
        // A cheap completeness check: the transport can fail at any of the
        // six steps, and none of the six produces
        // an unclassified outcome.
        for endpoint in ALL_ENDPOINTS {
            for err in [
                NetworkError::Connect,
                NetworkError::Tls,
                NetworkError::Io,
                NetworkError::BodyTooLarge { limit: 1 },
                NetworkError::DialRefused,
                NetworkError::Timeout {
                    phase: TimeoutPhase::Overall,
                },
            ] {
                let mapped = PortalError::from_transport(endpoint, err);
                assert!(mapped.code().starts_with("EDEN-"));
            }
        }
    }
}
