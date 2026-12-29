//! Web portal sign-in: six HTTPS + XML endpoints producing the
//! `(userId, gameToken)` pair the auth link hands to the auth server, with
//! the client's behaviour and its wire format. Eden-original; nothing in it
//! is copied from another project.
//!
//! # What this crate does not contain
//!
//! No HTTP, TLS or socket crate is named here, ever. The
//! transport is [`eden_network::http::HttpTransport`], which every test
//! substitutes for an in-crate double — which is what makes "fully testable
//! without touching the game's servers" true rather than aspirational.
//!
//! No `eden-text`, `eden-store`, `eden-container` or `eden-assets` either:
//! the XML scanner belongs beside the endpoints it serves, and
//! nothing on this path persists, which is what makes "no credential reaches
//! disk from the login path" structural rather than conventional.
//!
//! # Layering
//!
//! ```text
//!   bootstrap               where the sign-in is composed: the
//!         │                 injected form, and a thin default over
//!         ▼                 `eden_network::http::default_transport`
//!   flow::PortalClient      the single-slot operation queue: policy, budgets,
//!         │                 retry, the 2FA branch, the alias fan-out
//!         ├── creds         every credential newtype, Base64, the request
//!         │                 bodies -- the only module with a read-out
//!         ├── xml           the hand-written response scanner
//!         ├── endpoint      identity, host, path, the spawned rewrite
//!         ├── error         `EDEN-1301`…`EDEN-6203`
//!         └── mock          an in-process fake webgate for offline callers
//!                           not on any live path
//!                 │  one request in, one response or one classification out
//!                 ▼
//!   eden_network::http      HOW bytes move. A real transport | a double.
//! ```
//!
//! # Deliberate divergences from retail, all of them
//!
//! Each is a *policy* choice, and none is a
//! compatibility break: nothing outside Eden's process observes any of them.
//!
//! | Divergence | Why |
//! |---|---|
//! | One **10 s request deadline**, and a **60 s operation budget** | retail has no *request* deadline: it can wait without limit to resolve a name, 60 s to connect, 30 s to send and 30 s to receive |
//! | Bounded automatic retry of transport failures | retail retries nothing in this layer at all |
//! | An account chooser at n > 1 | retail errors out with code 245; the information to choose is right there |
//! | HTTP 429, 5xx, 404 and transport failure told apart | retail collapses them into 48 / 52 / 243 |
//! | No countdown on the 2FA prompt | no deadline is known to exist |
//! | An endpoint **identity** logged and shown, never the request target | endpoint #6's target carries a live session id |
//! | No OS user name, computer name or machine fingerprint | the auth link's, and not implemented here; recorded so the omission is deliberate |
//! | A `<Session>` that is empty or holds a byte outside `0x21..=0x7E` is `EDEN-6201` | the content goes into `Authorization`; server text with a CR/LF in it would be a header of the server's choosing |
//!
//! # Two things this crate refuses to distinguish
//!
//! - **"Wrong password" is not a message Eden may produce.** Nothing
//!   distinguishes it from any other 4xx with an `<Error>` body. The portal
//!   denies an account-enumeration oracle, and Eden must not invent one.
//! - **"Server full" / "already logged in" / "version mismatch"** — the
//!   meanings in the ~250-value network error code space are not known. Any
//!   Eden string claiming one would be fabricated.

pub mod bootstrap;
pub mod creds;
pub mod endpoint;
pub mod error;
pub mod flow;
pub mod mock;
pub mod xml;

pub use bootstrap::{
    LiveDialRequired, LivePortalClient, bootstrap, bootstrap_live, bootstrap_with_transport,
};
pub use creds::{
    AccountAlias, AccountLinkUrl, Base64Password, CreationFlags, GameToken, LoginName, OtpCode,
    Password, RefreshToken, SessionId, UserId,
};
// The permit TYPE, so `eden-client` can carry `&LiveDial` to `bootstrap_live`
// without naming `eden-network`. It re-exports the constructor too; the one
// mint site is `eden-cli`'s (the live-dial check).
// The operator-supplied portal host, for the one
// configuration parse that builds it (`eden_client::servers`).
pub use eden_network::http::HostOverride;
pub use eden_network::transport::dial::LiveDial;
pub use endpoint::{ALL_ENDPOINTS, Endpoint, HostConfig, MAX_RESPONSE_BYTES};
pub use error::{AuthType, DeadlineScope, ErrInfo, PortalError, UnreachableCause};
pub use flow::{
    Blocked, Clock, MAX_ATTEMPTS, OPERATION_BUDGET, PER_REQUEST_BUDGET, PortalClient, Progress,
    SignedIn, SystemClock,
};
pub use mock::{MockAccount, MockFault, MockWebgate};

#[cfg(test)]
mod double;

#[cfg(test)]
mod tests;
