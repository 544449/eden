//! The in-crate transport double, and a fake clock.
//!
//! No new
//! dependency, no bound port, no loopback server, no network in CI. The double
//! records the request it was given **as a value** and returns a scripted
//! answer, which is what makes the client's behaviour assertable: a loopback HTTP server
//! cannot observe the exact XML body bytes, the exact `Authorization` value, or the budget.
//!
//! # The three cases that are easy to get backwards
//!
//! A double that can only return well-formed responses tests none of them:
//!
//! 1. **A body *larger* than `max_response_bytes`** — [`Answer::Body`] is
//!    checked against the request's own ceiling, so the double enforces the
//!    rule rather than being told the outcome. That is the difference between
//!    testing the ceiling and asserting a constant.
//! 2. **A response that ends mid-body** — [`Answer::TruncatedBody`], which
//!    models a connection closing after the status line and part of the body.
//!    It is [`NetworkError::Io`], not a short `Ok`: a truncation must never
//!    reach the scanner as a valid document.
//! 3. **No answer at all** — [`Answer::Silent`], which consumes the
//!    request's whole budget off the [`FakeClock`] and returns
//!    `Timeout { phase: ReceiveHeaders }`, i.e. "the host accepted the
//!    connection and never answered". This is the case that makes the
//!    operation budget observable, because it is the only one that spends
//!    time.
//!
//! [`Answer::Slow`] is a fourth, added because the *`min`* half of
//! the two budgets needs a request that takes time and then succeeds.
//!
//! # It does not implement the deadline
//!
//! The double is not a transport and does not pretend to be one: it takes
//! `budget` as data and records it. What the real transport owes — setting the
//! deadline **on the HTTP client**, per request, never wrapping the call — is
//! `eden-network`'s, and its falsifiable trigger (a stub
//! listener that accepts and sends no byte, with the IO pool's in-flight count
//! back to zero before the assertion) needs a real socket and belongs there.

use core::time::Duration;
use std::sync::Mutex;
use std::time::Instant;

use eden_network::http::{
    HttpMethod, HttpRequest, HttpResponse, HttpTransport, NetworkError, TimeoutPhase,
};

use crate::flow::Clock;

/// A clock a test drives by hand.
///
/// The operation budget is only a mechanism if a test can watch it fire, and
/// a test that watches a 60-second budget by waiting 60 seconds is a test
/// nobody runs.
pub(crate) struct FakeClock {
    now: Mutex<Instant>,
}

/// Opaque, for the same reason [`FakeTransport`]'s is.
///
/// `PortalClient` derives `Debug` over its clock, so a derived impl here puts
/// the origin `Instant` — nanoseconds off the machine's uptime counter, a
/// different 19-digit decimal every run — inside `format!("{client:?}")`. The
/// redaction sweep searches that render for substrings, and a short decimal
/// needle collides with those digits at a low but real rate: about 5 in 300
/// runs of `no_request_length_is_derivable_from_anything_the_flow_exposes`,
/// whose needle `180` matched inside `Instant { t: …517441803s }`.
///
/// The seed itself is not the defect. `Instant` has no constructor but
/// [`Instant::now`], and nothing reads the origin's *value*: the clock is
/// hand-driven through [`FakeClock::advance`] and every assertion on it is a
/// difference of instants. What must not happen is the origin reaching a
/// rendering that a test asserts over.
impl core::fmt::Debug for FakeClock {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("FakeClock { .. }")
    }
}

impl FakeClock {
    pub(crate) fn new() -> Self {
        Self {
            now: Mutex::new(Instant::now()),
        }
    }

    /// Moves time forward. Used by the double to spend a request's budget and
    /// by [`Clock::sleep`] to spend a backoff.
    pub(crate) fn advance(&self, by: Duration) {
        let mut now = self.now.lock().expect("fake clock is not poisoned");
        *now = now.checked_add(by).unwrap_or(*now);
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Instant {
        *self.now.lock().expect("fake clock is not poisoned")
    }

    fn sleep(&self, duration: Duration) {
        // The backoff counts against the operation budget exactly as a real
        // sleep would, which is the property the budget arithmetic rests on.
        self.advance(duration);
    }
}

/// What the double answers with.
#[derive(Clone, Debug)]
pub(crate) enum Answer {
    /// A complete response. Checked against the request's
    /// `max_response_bytes` — a longer body becomes
    /// [`NetworkError::BodyTooLarge`], because that is what the real
    /// transport does and the double must not be the one deciding.
    Body { status: u16, body: Vec<u8> },
    /// The connection closed after `delivered` bytes of a body that declared
    /// more. `NetworkError::Io`.
    TruncatedBody {
        /// What arrived before the close. Never handed up: a truncation is an
        /// error, never a short read.
        delivered: usize,
    },
    /// The host accepted the connection and never answered. Consumes the
    /// request's whole budget.
    Silent,
    /// The exchange took `elapsed` and then succeeded. For the `min` half of
    /// the two budgets.
    Slow {
        elapsed: Duration,
        status: u16,
        body: Vec<u8>,
    },
    /// Any other transport classification, verbatim.
    Transport(NetworkError),
}

impl Answer {
    /// A `200` carrying `body`.
    pub(crate) fn ok(body: &str) -> Self {
        Self::Body {
            status: 200,
            body: body.as_bytes().to_vec(),
        }
    }

    /// A non-2xx carrying `body`. A real rejection
    /// is `400` with a top-level self-closing `<Error …/>`.
    pub(crate) fn status(status: u16, body: &str) -> Self {
        Self::Body {
            status,
            body: body.as_bytes().to_vec(),
        }
    }
}

/// One request, as the double saw it.
///
/// Everything here is recorded from the request *value*. The credential
/// material is read through the `Opaque` escapes, which is admissible in a
/// test binary and is the whole reason a double is preferred to a
/// loopback server.
#[derive(Clone, Debug)]
pub(crate) struct Seen {
    pub(crate) method: HttpMethod,
    pub(crate) scheme: eden_core::Scheme,
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) path: String,
    pub(crate) query: Option<String>,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: String,
    pub(crate) max_response_bytes: usize,
    pub(crate) budget: Duration,
}

impl Seen {
    /// The `Authorization` value, if one was sent.
    pub(crate) fn authorization(&self) -> Option<&str> {
        self.headers
            .iter()
            .find(|(name, _)| name == "Authorization")
            .map(|(_, value)| value.as_str())
    }
}

/// The double.
pub(crate) struct FakeTransport {
    script: Mutex<Vec<Answer>>,
    seen: Mutex<Vec<Seen>>,
    clock: std::sync::Arc<FakeClock>,
}

/// Opaque, deliberately.
///
/// [`HttpTransport`] requires `Debug`, and `PortalClient` derives `Debug`
/// over its transport — so a derived impl here would put every recorded body
/// and header inside `format!("{client:?}")` and the redaction sweep would be
/// asserting on the *double's* recording rather than on the production type's
/// fields. The recorded requests are a test surface reached through
/// [`FakeTransport::seen`]; they are not a rendering.
impl core::fmt::Debug for FakeTransport {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("FakeTransport { .. }")
    }
}

impl FakeTransport {
    /// A double that answers `script` in order. Running off the end is a
    /// panic in the test, not a silent success — an exhausted script means the
    /// flow made a request the test did not predict, which is the finding.
    pub(crate) fn new(clock: std::sync::Arc<FakeClock>, script: Vec<Answer>) -> Self {
        let mut reversed = script;
        reversed.reverse();
        Self {
            script: Mutex::new(reversed),
            seen: Mutex::new(Vec::new()),
            clock,
        }
    }

    /// Every request the flow made, in order.
    pub(crate) fn seen(&self) -> Vec<Seen> {
        self.seen.lock().expect("not poisoned").clone()
    }

    /// The request at `index`.
    pub(crate) fn nth(&self, index: usize) -> Seen {
        self.seen().get(index).cloned().unwrap_or_else(|| {
            panic!(
                "the flow made fewer than {} requests",
                index.saturating_add(1)
            )
        })
    }

    fn record(&self, req: &HttpRequest<'_>) {
        let seen = Seen {
            method: req.method,
            scheme: req.origin.scheme(),
            host: req.origin.host().to_owned(),
            port: req.origin.port(),
            path: req.path.to_owned(),
            query: req
                .query
                .map(|q| String::from_utf8_lossy(q.as_bytes_on_wire()).into_owned()),
            headers: req
                .headers
                .iter()
                .map(|(name, value)| {
                    (
                        (*name).to_owned(),
                        String::from_utf8_lossy(value.as_bytes_on_wire()).into_owned(),
                    )
                })
                .collect(),
            body: String::from_utf8_lossy(req.body.as_bytes_on_wire()).into_owned(),
            max_response_bytes: req.max_response_bytes,
            budget: req.budget,
        };
        self.seen.lock().expect("not poisoned").push(seen);
    }
}

impl HttpTransport for FakeTransport {
    fn execute(&self, req: &HttpRequest<'_>) -> Result<HttpResponse, NetworkError> {
        self.record(req);
        let answer = self
            .script
            .lock()
            .expect("not poisoned")
            .pop()
            .unwrap_or_else(|| {
                panic!(
                    "the flow made an unscripted request to {} (budget {:?})",
                    req.path, req.budget
                )
            });

        match answer {
            Answer::Body { status, body } => {
                // The ceiling is the *request's*, enforced here so that a test
                // for it is a test of the rule rather than of a constant.
                if body.len() > req.max_response_bytes {
                    return Err(NetworkError::BodyTooLarge {
                        limit: req.max_response_bytes,
                    });
                }
                Ok(HttpResponse { status, body })
            }
            Answer::Slow {
                elapsed,
                status,
                body,
            } => {
                self.clock.advance(elapsed);
                if body.len() > req.max_response_bytes {
                    return Err(NetworkError::BodyTooLarge {
                        limit: req.max_response_bytes,
                    });
                }
                Ok(HttpResponse { status, body })
            }
            // A body that stopped halfway is not a short read. Nothing is
            // handed up, so the scanner never sees a truncated document.
            Answer::TruncatedBody { delivered } => {
                let _ = delivered;
                Err(NetworkError::Io)
            }
            Answer::Silent => {
                self.clock.advance(req.budget);
                Err(NetworkError::Timeout {
                    phase: TimeoutPhase::ReceiveHeaders,
                })
            }
            Answer::Transport(err) => Err(err),
        }
    }
}
