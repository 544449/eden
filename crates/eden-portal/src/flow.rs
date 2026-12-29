//! Leg A's state machine: a single-slot operation queue, not a state enum.
//!
//! The sign-in's steps, the two budgets and the slot; policy here,
//! mechanism in `eden-network`.
//!
//! # It is not a state machine with a session
//!
//! At most one portal operation is in flight at a time. The steps are
//! **positions in a single-slot operation queue**, and an implementer must not
//! turn them into an enum the UI switches on. The only durable state is the
//! session id and the `(userId, gameToken)` pair.
//!
//! The UI has exactly three states across the whole of `Authenticating`:
//! working, blocked, stopped. Slot occupied implies working; the converse is
//! false, because Eden is also working in the gaps between steps.
//!
//! # The slot is the borrow checker
//!
//! A move-only permit obtained from the portal client and consumed by the
//! operation would make `EDEN-6203` ('slot busy') a compile error rather than a
//! diagnosable defect. Every operation here takes `&mut self` and
//! [`HttpTransport::execute`] is blocking, so a second concurrent operation
//! **does not typecheck** — which does the same with a mechanism Rust already
//! has, with no permit type to thread through. What an epoch on such a permit
//! would add is *cancellation*, which Leg A has no caller for yet; when a UI can
//! cancel mid-flight, the epoch is the thing to add, and this note is its
//! marker.
//!
//! `EDEN-6203` stays reachable for an operation requested with no session, or
//! a second factor that was never asked for. Both are Eden defects, and having
//! a code for them is what makes reaching one diagnosable.
//!
//! # The two budgets
//!
//! | Budget | Value | Whose |
//! |---|---|---|
//! | Per *request* — the seam's eighth field | **10 s** | policy choice |
//! | Per *operation* — held here | **60 s** | policy choice |
//!
//! Every request is issued with `min(per_request, remaining_operation)`, so a
//! whole sign-in cannot exceed the operation budget however many attempts it
//! makes. 60 s is chosen to **bind**: five 10 s attempts plus backoff exhaust
//! it, so the `min` is load-bearing rather than decorative — and an operation
//! budget that never fires is indistinguishable from one that was never wired
//! up. `tests::the_operation_budget_not_the_request_budget_ends_the_attempt`
//! and `tests::the_min_binds_when_the_operation_budget_runs_low` are the
//! two halves of that, and they are a requirement rather than a courtesy.
//!
//! 10 s is a **policy choice**, one overall deadline per request. Retail waits
//! up to 60 s for a connection, so Eden abandons at 10 s a connection retail
//! would have given another 50. Bounded automatic retry covers it and the user
//! sees "attempt 2 of 5". Nothing outside Eden's process observes it.
//!
//! # What is retried here, and what is not
//!
//! Only **transport** failures: `EDEN-1301` and `EDEN-1303`. `EDEN-1302` (TLS)
//! is excluded by the code table itself — its causes are a
//! TLS-inspecting proxy, a TLS-inspecting antivirus, or a badly wrong system
//! clock, none of which resolve themselves, and automatic retry would hide the
//! cause behind five identical failures.
//!
//! `EDEN-1304` (5xx) and `EDEN-1305` (429) are **not** retried inside an
//! operation, and that is arithmetic rather than preference: the user strings
//! promise the user 30 s and 60 s respectively, and neither fits inside a 60 s
//! operation budget. They are returned with their
//! [`Retry`](eden_core::error::Retry) policy so the caller retries as a *new*
//! operation, which is what those numbers describe.
//!
//! Retail retries nothing here at all, so all of this is a deliberate
//! divergence, documented as one.

use core::fmt;
use core::time::Duration;
use std::time::Instant;

use eden_core::error::Classify;
use eden_core::{IdentKind, Opaque, ident_hash};
use eden_network::http::{HttpRequest, HttpResponse, HttpTransport};

use crate::creds::{
    AccountAlias, AccountLinkUrl, AuthHeader, CreationFlags, GameToken, LoginName, MagicTokenQuery,
    OtpCode, Password, RefreshToken, ResponseBody, SessionId, UserId, XmlBody,
    anonymous_authorization,
};
use crate::endpoint::{Endpoint, HostConfig, MAX_RESPONSE_BYTES};
use crate::error::{AuthType, DeadlineScope, PortalError};
use crate::{creds, xml};

/// The per-request wall-clock budget, a policy choice.
pub const PER_REQUEST_BUDGET: Duration = Duration::from_secs(10);

/// The operation-level budget, held by this crate and chosen to bind.
// Seconds on purpose: the operation budget is stated as 60 seconds; `from_mins(1)` would make a
// grep for that number fail.
pub const OPERATION_BUDGET: Duration = Duration::from_secs(60);

/// How many attempts one request gets before the failure is reported.
///
/// Eden's own number. The user-facing strings say "attempt 2 of 5".
pub const MAX_ATTEMPTS: u32 = 5;

/// The first backoff step; each subsequent attempt doubles it.
const BACKOFF_BASE: Duration = Duration::from_secs(2);

/// Where the wall clock comes from.
///
/// Injected rather than read from `std` directly for one reason that is worth
/// the trait: the operation budget is only a mechanism if a test can *observe*
/// it firing, and a test that observes a 60-second budget by waiting 60
/// seconds is a test nobody runs. Deterministic tests, applied
/// to the one piece of Leg A that is about time.
pub trait Clock: fmt::Debug + Send + Sync {
    /// The current instant.
    fn now(&self) -> Instant;

    /// Waits for `duration` — the retry backoff, and nothing else.
    ///
    /// This is **not** a request deadline and must never be used as one. The
    /// deadline goes on the HTTP client, per request; a sleep beside a call
    /// that is still running is only a watchdog.
    fn sleep(&self, duration: Duration);
}

/// So that a caller can share one clock between the client and whatever else
/// needs to agree with it — which is how a test drives both the flow and its
/// transport double off the same instant.
impl<C: Clock + ?Sized> Clock for std::sync::Arc<C> {
    fn now(&self) -> Instant {
        (**self).now()
    }

    fn sleep(&self, duration: Duration) {
        (**self).sleep(duration);
    }
}

/// The real clock.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn sleep(&self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

/// One operation's budget.
#[derive(Clone, Copy, Debug)]
struct Operation {
    deadline: Instant,
}

impl Operation {
    fn start(clock: &dyn Clock) -> Self {
        Self {
            // `checked_add` rather than `+`: an `Instant` near the
            // representable maximum is not a case this code can produce, but
            // it is not a case it should panic on either.
            deadline: clock
                .now()
                .checked_add(OPERATION_BUDGET)
                .unwrap_or_else(|| clock.now()),
        }
    }

    fn remaining(&self, clock: &dyn Clock) -> Duration {
        self.deadline.saturating_duration_since(clock.now())
    }
}

/// What the flow is waiting on a human for. Neither is a failure.
///
/// These are `blocked_on` values — the client is *healthy
/// and waiting*, not failing. Presenting them as `Failed` would be a modelling
/// error.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Blocked {
    /// `EDEN-3204`. `<AuthType>` other than `None` came back instead of
    /// `<UserId>`.
    ///
    /// **No countdown on this prompt.** No time limit is known for it, and it
    /// is not known whether `ExpiresIn` bounds the session bearer, so showing
    /// one would be inventing a deadline. Eden's 10 s request deadline is not a
    /// countdown on this prompt and must never be rendered as one.
    SupplySecondFactor {
        /// Which method, from the six-entry table. Selects a prompt string;
        /// it is never interpolated into one.
        method: AuthType,
    },

    /// `EDEN-3208`. More than one `gw1` alias.
    ///
    /// **Retail errors out here** (code 245); choosing an account is a
    /// separate action there. Eden presenting a chooser instead is a
    /// **deliberate divergence and an improvement**.
    ChooseGameAccount {
        /// How many. Only the count is rendered in the heading region; the
        /// alias strings appear only in the chooser control the user is about
        /// to act on.
        count: u32,
    },
}

impl Blocked {
    /// The code-table code, for the log join key. Neither has
    /// user-facing *error* text; the user strings have their prompts.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::SupplySecondFactor { .. } => "EDEN-3204",
            Self::ChooseGameAccount { .. } => "EDEN-3208",
        }
    }
}

/// What the portal produced. Everything after this is the auth server's
/// problem.
///
/// "Authenticated" is not a client state; it is the possession of a `(userId,
/// gameToken)` pair plus a live encrypted auth-server socket.
#[derive(Debug)]
pub struct SignedIn {
    /// `<UserId>` — `AUTH_CMSG` 56 field 2.
    pub user_id: UserId,
    /// `<Token>` — `AUTH_CMSG` 56 field 3.
    pub game_token: GameToken,
    /// `<RefreshToken>`, where the login response carried one.
    pub refresh_token: Option<RefreshToken>,
    /// `<ExpiresIn>`, in seconds.
    ///
    /// The unit is seconds. **It is not known whether it bounds the `<Session>`
    /// bearer or only the refresh token**, so Eden does not pre-flight an
    /// expiry check on it and does not report "your sign-in session expired".
    pub expires_in: Option<Duration>,
}

/// How far the flow got.
#[derive(Debug)]
pub enum Progress {
    /// The portal's work is done.
    Complete(SignedIn),
    /// Nothing is in flight and Eden cannot proceed without the human.
    Blocked(Blocked),
}

/// What the flow is holding between calls.
#[derive(Debug, Default)]
enum Pending {
    #[default]
    Nothing,
    SecondFactor,
    AccountChoice(Vec<AccountAlias>),
}

/// The portal client.
///
/// One method per user-visible step, an explicit `Option<SessionId>`, and no
/// `PortalState` enum.
#[derive(Debug)]
pub struct PortalClient<T, C = SystemClock> {
    transport: T,
    clock: C,
    hosts: HostConfig,
    session: Option<SessionId>,
    user_id: Option<UserId>,
    refresh_token: Option<RefreshToken>,
    expires_in: Option<Duration>,
    pending: Pending,
    next_request_id: u64,
}

impl<T: HttpTransport> PortalClient<T, SystemClock> {
    /// A client on the real clock.
    #[must_use]
    pub fn new(transport: T, hosts: HostConfig) -> Self {
        Self::with_clock(transport, hosts, SystemClock)
    }
}

impl<T: HttpTransport, C: Clock> PortalClient<T, C> {
    /// A client on a caller-supplied clock. See [`Clock`] for why the seam
    /// exists.
    #[must_use]
    pub fn with_clock(transport: T, hosts: HostConfig, clock: C) -> Self {
        Self {
            transport,
            clock,
            hosts,
            session: None,
            user_id: None,
            refresh_token: None,
            expires_in: None,
            pending: Pending::Nothing,
            next_request_id: 1,
        }
    }

    /// A client for one [`Self::account_site_link`] on another thread: this
    /// one's transport, clock, hosts and session, nothing else; what it does
    /// never reaches this client. `None` with no session. The request may
    /// take up to [`OPERATION_BUDGET`], so it must not run on a thread that
    /// keeps a game connection alive.
    #[must_use]
    pub fn site_link_client(&self) -> Option<Self>
    where
        T: Clone,
        C: Clone,
    {
        let session = self.session.as_ref()?.duplicate();
        Some(Self {
            session: Some(session),
            next_request_id: self.next_request_id,
            ..Self::with_clock(
                self.transport.clone(),
                self.hosts.clone(),
                self.clock.clone(),
            )
        })
    }

    /// Whether an `Authorization` header carrying a session would be sent.
    ///
    /// The `session.present` log field — presence, never the value.
    #[must_use]
    pub const fn session_present(&self) -> bool {
        self.session.is_some()
    }

    // --- operations ----------------------------------------------------

    /// Steps 1 and 2, then as far as the response allows.
    ///
    /// `GET /session/create.xml` with `Authorization: Arena
    /// 0`, then `POST /users/login.xml` with the session. A `<UserId>` runs on
    /// into the account list; an `<AuthType>` stops and asks for a second
    /// factor.
    ///
    /// # Errors
    ///
    /// Any [`PortalError`]. A failure at either step leaves the client usable:
    /// the session, where one was obtained, is kept, because `EDEN-6203`'s
    /// "no session" case is a defect and not a state a retry should re-enter.
    pub fn sign_in(
        &mut self,
        login: &LoginName,
        password: &Password,
        flags: CreationFlags,
    ) -> Result<Progress, PortalError> {
        let op = Operation::start(&self.clock);
        self.pending = Pending::Nothing;
        // A new sign-in carries nothing of an earlier one's credentials.
        self.user_id = None;
        self.refresh_token = None;
        self.expires_in = None;

        // Step 1 --- `GET /session/create.xml`, `Arena 0`.
        let (status, body) = self.exchange(
            &op,
            Endpoint::SessionCreate,
            Some(&anonymous_authorization()),
            None,
            None,
        )?;
        let text = body.as_str_on_wire();
        Self::check_error_element(Endpoint::SessionCreate, status, text)?;
        let session = xml::element(text, "Session").ok_or(PortalError::MalformedResponse {
            endpoint: Endpoint::SessionCreate,
            what: "missing <Session> element",
        })?;
        let session = usable_session(session).ok_or(PortalError::MalformedResponse {
            endpoint: Endpoint::SessionCreate,
            what: "<Session> is not a usable header value",
        })?;
        self.session = Some(session);

        // Step 2 --- `POST /users/login.xml`.
        tracing::debug!(
            account.hash = %ident_hash(IdentKind::LoginName, login.ident_bytes()),
            "signing in"
        );
        let body = creds::login_body(login, password, flags);
        let outcome = self.post_login(&op, Endpoint::UsersLogin, &body)?;
        match outcome {
            LoginOutcome::SecondFactor(method) => {
                self.pending = Pending::SecondFactor;
                Ok(Progress::Blocked(Blocked::SupplySecondFactor { method }))
            }
            LoginOutcome::Authenticated => self.after_login(&op),
        }
    }

    /// Step 3 — `POST /my_account/upgrade_login.xml` with the user's code.
    ///
    /// `allowlist_ip` adds `<AllowlistIp/>`, i.e. "remember this IP".
    ///
    /// This starts a **new** operation budget. The human's pause at the prompt
    /// is not on Eden's clock: nothing
    /// bounds how long a user may sit at the 2FA prompt with no request in
    /// flight, and charging that time against the sign-in's 60 s would be
    /// exactly the invented deadline that section forbids showing.
    ///
    /// # Errors
    ///
    /// [`PortalError::OperationOutOfOrder`] if no second factor was asked
    /// for, or if there is no session; otherwise any [`PortalError`]. A
    /// rejected code is `EDEN-3205` (`EDEN-3203` for server code 42, which
    /// the client shows as it is on this step). This client leaves itself
    /// at the prompt, so a second call is accepted, but the retail client
    /// does not re-prompt: it closes the second-factor dialog and shows the
    /// login's error box for the server code, and the user signs in again.
    /// `eden-client`'s flow ends the attempt the same way.
    pub fn submit_second_factor(
        &mut self,
        otp: &OtpCode,
        allowlist_ip: bool,
    ) -> Result<Progress, PortalError> {
        if !matches!(self.pending, Pending::SecondFactor) {
            return Err(PortalError::OperationOutOfOrder {
                what: "a second factor was submitted when none was requested",
            });
        }
        let op = Operation::start(&self.clock);
        let body = creds::second_factor_body(otp, allowlist_ip);
        match self.post_login(&op, Endpoint::LoginUpgrade, &body)? {
            // A second `<AuthType>` in answer to an OTP is not a reply Eden
            // handles, and re-prompting on it would loop.
            LoginOutcome::SecondFactor(_) => Err(PortalError::MalformedResponse {
                endpoint: Endpoint::LoginUpgrade,
                what: "the reply asked for a second factor again",
            }),
            LoginOutcome::Authenticated => {
                self.pending = Pending::Nothing;
                self.after_login(&op)
            }
        }
    }

    /// Step 5 for a chosen alias, after [`Blocked::ChooseGameAccount`].
    ///
    /// # Errors
    ///
    /// [`PortalError::OperationOutOfOrder`] if no choice is outstanding or
    /// `index` is out of range; otherwise any [`PortalError`].
    pub fn choose_account(&mut self, index: usize) -> Result<Progress, PortalError> {
        let Pending::AccountChoice(aliases) = &self.pending else {
            return Err(PortalError::OperationOutOfOrder {
                what: "an account was chosen when no choice was outstanding",
            });
        };
        let Some(alias) = aliases.get(index) else {
            return Err(PortalError::OperationOutOfOrder {
                what: "the chosen account index is out of range",
            });
        };
        let alias = AccountAlias::new(alias.as_str_for_chooser().to_owned());
        let op = Operation::start(&self.clock);
        let signed_in = self.request_game_token(&op, &alias)?;
        self.pending = Pending::Nothing;
        Ok(Progress::Complete(signed_in))
    }

    /// The aliases [`Blocked::ChooseGameAccount`] offers, in the account
    /// list's order (the order [`Self::choose_account`]'s index counts);
    /// empty when no choice is outstanding. For the chooser control only
    /// ([`AccountAlias::as_str_for_chooser`]).
    #[must_use]
    pub fn account_choices(&self) -> &[AccountAlias] {
        match &self.pending {
            Pending::AccountChoice(aliases) => aliases,
            Pending::Nothing | Pending::SecondFactor => &[],
        }
    }

    /// Endpoint #6 — the "open my account page" affordance.
    ///
    /// Not on the sign-in path and it does not claim the slot; it needs only
    /// a session.
    ///
    /// The returned [`AccountLinkUrl`] is handed to the OS browser opener and
    /// **never rendered**. There is no "copy link"
    /// affordance and no "if the browser didn't open, use this address"
    /// fallback.
    ///
    /// # Errors
    ///
    /// [`PortalError::AccountSiteLinkFailed`] (`EDEN-3211`) for anything the
    /// request itself did, or [`PortalError::OperationOutOfOrder`] with no
    /// session.
    pub fn account_site_link(&mut self) -> Result<AccountLinkUrl, PortalError> {
        let Some(session) = &self.session else {
            return Err(PortalError::OperationOutOfOrder {
                what: "an account-site link was requested with no session",
            });
        };
        let query = session.magic_token_query_on_wire();
        // #6 to a custom TLS portal skips its certificate as
        // the portal's own requests do; said once per request, the host only
        // (the query is a bearer credential and is never logged).
        if let Some(portal) = self.hosts.unverified_portal() {
            tracing::warn!(
                host = portal.host(),
                "account-site link: the custom portal's certificate is not verified"
            );
        }
        let op = Operation::start(&self.clock);

        // Every failure of this endpoint is EDEN-3211: the failure is
        // reportable and the success value is not, and the details block is
        // fixed at the identity, the host, the status and the code. `accept`
        // already maps a non-2xx on this endpoint to 3211; this covers the
        // transport failures, which would otherwise surface as EDEN-1301 and
        // lose the "which of the two hosts" distinction that is the whole
        // diagnostic value of #6 being on a different host.
        let (_, body) = self
            .exchange(&op, Endpoint::MagicToken, None, None, Some(&query))
            .map_err(|err| match err {
                PortalError::AccountSiteLinkFailed { .. } => err,
                other => PortalError::AccountSiteLinkFailed {
                    status: status_of(&other),
                },
            })?;
        let token = xml::element(body.as_str_on_wire(), "token")
            .filter(|t| usable_link_token(t))
            .ok_or(PortalError::AccountSiteLinkFailed { status: None })?;
        let origin = self.hosts.account_link_origin();
        Ok(AccountLinkUrl::from_token(&origin, token))
    }

    // --- steps ---------------------------------------------------------

    /// Endpoints #2 and #3, which read the same element set.
    fn post_login(
        &mut self,
        op: &Operation,
        endpoint: Endpoint,
        body: &XmlBody,
    ) -> Result<LoginOutcome, PortalError> {
        let auth = self.authorization(endpoint)?;
        let (status, response) = self.exchange(op, endpoint, Some(&auth), Some(body), None)?;
        let text = response.as_str_on_wire();
        Self::check_error_element(endpoint, status, text)?;

        // `<RefreshToken>` and `<ExpiresIn>` ride along on either reply.
        if let Some(token) = xml::element(text, "RefreshToken") {
            self.refresh_token = Some(RefreshToken::new(token.to_owned()));
        }
        self.expires_in = xml::element(text, "ExpiresIn")
            .and_then(|s| s.trim().parse::<u64>().ok())
            .map(Duration::from_secs);
        // `has_refresh_token` is presence, never the value; `auth.expires_in_s`
        // is a duration and carries nothing identifying. Two call sites rather than an `Option`
        // field, because
        // `tracing` has no `Value` impl for `Option<u64>` and a sentinel `0`
        // in a diagnostic is the lie refused in the length case.
        if let Some(expires) = self.expires_in {
            tracing::debug!(
                has_refresh_token = self.refresh_token.is_some(),
                auth.expires_in_s = expires.as_secs(),
                "login reply read"
            );
        } else {
            tracing::debug!(
                has_refresh_token = self.refresh_token.is_some(),
                "login reply read"
            );
        }

        if let Some(user_id) = xml::element(text, "UserId") {
            let bytes = xml::parse_guid(user_id).ok_or(PortalError::MalformedResponse {
                endpoint,
                what: "<UserId> is not a GUID",
            })?;
            self.user_id = Some(UserId::new(bytes));
            return Ok(LoginOutcome::Authenticated);
        }

        // `<AuthType>` *instead of* `<UserId>` means 2FA.
        if let Some(name) = xml::element(text, "AuthType") {
            let method = AuthType::from_name(name).ok_or(PortalError::MalformedResponse {
                endpoint,
                what: "unknown AuthType",
            })?;
            if method == AuthType::None {
                // `None` is the table's "not a prompt -- proceed" value, and
                // proceeding needs a `<UserId>` that is not here.
                return Err(PortalError::MalformedResponse {
                    endpoint,
                    what: "AuthType None arrived without a <UserId>",
                });
            }
            return Ok(LoginOutcome::SecondFactor(method));
        }

        Err(PortalError::MalformedResponse {
            endpoint,
            what: "the reply carried neither <UserId> nor <AuthType>",
        })
    }

    /// Step 4 and its three outcomes, then step 5 where there is no choice to
    /// make.
    fn after_login(&mut self, op: &Operation) -> Result<Progress, PortalError> {
        let auth = self.authorization(Endpoint::AccountList)?;
        let body = creds::account_list_body();
        let (status, response) =
            self.exchange(op, Endpoint::AccountList, Some(&auth), Some(&body), None)?;
        let text = response.as_str_on_wire();

        // The n == 0 arm needs to know whether a server error came with it,
        // so the `<Error>` check is inspected rather than short-circuited.
        let server_error = xml::error_info(text);
        let rows = xml::elements(text, "Row").ok_or(PortalError::MalformedResponse {
            endpoint: Endpoint::AccountList,
            what: "the account list ended inside a <Row>",
        })?;
        let aliases: Vec<AccountAlias> = rows
            .iter()
            .filter_map(|row| xml::element(row, "Alias"))
            .map(|alias| AccountAlias::new(alias.to_owned()))
            .collect();
        let count = u32::try_from(aliases.len()).unwrap_or(u32::MAX);
        tracing::debug!(
            portal.op = Endpoint::AccountList.id(),
            http.status = status,
            aliases.count = count,
            "account list read"
        );

        // With no rows the client's code is 244, or 249 with a server error.
        match (count, server_error) {
            (0, Some(info)) => Err(PortalError::NoGameAccountWithServerError { info }),
            (0, None) => Err(PortalError::NoGameAccount),
            // Rows *and* an `<Error>` is an unexpected shape. Eden does not
            // guess which half to believe: it reports the server's code and
            // stops.
            (_, Some(info)) => Err(PortalError::UnrecognisedServerCode {
                endpoint: Endpoint::AccountList,
                info,
            }),
            (1, None) => {
                let alias = aliases.first().ok_or(PortalError::MalformedResponse {
                    endpoint: Endpoint::AccountList,
                    what: "the alias list disagreed with its own count",
                })?;
                // n == 1 auto-selects with no UI at all. This matches retail
                // exactly: the client selects the single alias directly.
                let signed_in = self.request_game_token(op, alias)?;
                Ok(Progress::Complete(signed_in))
            }
            (_, None) => {
                self.pending = Pending::AccountChoice(aliases);
                Ok(Progress::Blocked(Blocked::ChooseGameAccount { count }))
            }
        }
    }

    /// Step 5 — `POST /my_account/token.xml`.
    fn request_game_token(
        &mut self,
        op: &Operation,
        alias: &AccountAlias,
    ) -> Result<SignedIn, PortalError> {
        let auth = self.authorization(Endpoint::AccountToken)?;
        let body = creds::game_token_body(alias);
        let (status, response) =
            self.exchange(op, Endpoint::AccountToken, Some(&auth), Some(&body), None)?;
        let text = response.as_str_on_wire();
        Self::check_error_element(Endpoint::AccountToken, status, text)?;

        let token = xml::element(text, "Token").ok_or(PortalError::MalformedResponse {
            endpoint: Endpoint::AccountToken,
            what: "missing <Token> element",
        })?;
        let bytes = xml::parse_guid(token).ok_or(PortalError::MalformedResponse {
            endpoint: Endpoint::AccountToken,
            what: "<Token> is not a GUID",
        })?;
        let user_id = self
            .user_id
            .take()
            .ok_or(PortalError::OperationOutOfOrder {
                what: "a game token was requested before a user id was known",
            })?;

        Ok(SignedIn {
            user_id,
            game_token: GameToken::new(bytes),
            refresh_token: self.refresh_token.take(),
            expires_in: self.expires_in.take(),
        })
    }

    // --- the request itself ---------------------------------------------

    /// The `Authorization` value for a step that needs a session.
    fn authorization(&self, endpoint: Endpoint) -> Result<AuthHeader, PortalError> {
        self.session
            .as_ref()
            .map(SessionId::authorization_on_wire)
            .ok_or(PortalError::OperationOutOfOrder {
                what: match endpoint {
                    Endpoint::LoginUpgrade => "a second factor was submitted with no session",
                    Endpoint::AccountList => "the account list was requested with no session",
                    _ => "a portal step was requested with no session",
                },
            })
    }

    /// Issues one request, retrying transport failures within the operation
    /// budget.
    ///
    /// The budget passed to the transport is
    /// `min(PER_REQUEST_BUDGET, remaining_operation_budget)` — one `min`, no
    /// new machinery, and a whole sign-in cannot exceed the operation budget
    /// however many attempts it makes.
    fn exchange(
        &mut self,
        op: &Operation,
        endpoint: Endpoint,
        auth: Option<&AuthHeader>,
        body: Option<&XmlBody>,
        query: Option<&MagicTokenQuery>,
    ) -> Result<(u16, ResponseBody), PortalError> {
        let target = endpoint.target(&self.hosts);
        let header_slot;
        let headers: &[(&str, Opaque<'_>)] = match auth {
            // Exactly one header is ever sent by this path.
            // There is no header collection to print.
            Some(header) => {
                header_slot = [("Authorization", header.opaque_on_wire())];
                &header_slot
            }
            None => &[],
        };
        let body_opaque =
            body.map_or_else(|| Opaque::new(&[], "request body"), XmlBody::opaque_on_wire);
        let query_opaque = query.map(MagicTokenQuery::opaque_on_wire);

        let request_id = self.next_request_id;
        self.next_request_id = self.next_request_id.wrapping_add(1);

        let mut attempt: u32 = 1;
        loop {
            let remaining = op.remaining(&self.clock);
            if remaining.is_zero() {
                return Err(operation_deadline(endpoint));
            }
            let budget = remaining.min(PER_REQUEST_BUDGET);

            let request = HttpRequest {
                method: endpoint.method(),
                origin: &target.origin,
                path: &target.path,
                query: query_opaque,
                headers,
                body: body_opaque,
                max_response_bytes: MAX_RESPONSE_BYTES,
                budget,
            };

            // `portal.op` is the identity, never the
            // path, and no request length appears.
            tracing::debug!(
                req.id = request_id,
                portal.op = endpoint.id(),
                http.method = endpoint.method().as_str(),
                session.present = self.session.is_some(),
                attempt,
                "portal request"
            );

            let outcome = self.transport.execute(&request);
            match outcome {
                Ok(response) => return Self::accept(endpoint, response),
                Err(net) => {
                    let err = PortalError::from_transport(endpoint, net);
                    if !is_retryable(&err) || attempt >= MAX_ATTEMPTS {
                        return Err(err);
                    }
                    let backoff = backoff_for(attempt);
                    if backoff >= op.remaining(&self.clock) {
                        return Err(operation_deadline(endpoint));
                    }
                    tracing::debug!(
                        req.id = request_id,
                        portal.op = endpoint.id(),
                        err.code = err.code(),
                        attempt,
                        backoff_ms = u64::try_from(backoff.as_millis()).unwrap_or(u64::MAX),
                        "portal request failed; retrying"
                    );
                    self.clock.sleep(backoff);
                    attempt = attempt.saturating_add(1);
                }
            }
        }
    }

    /// Turns a completed exchange into a body, or into the classified failure
    /// its status implies.
    fn accept(
        endpoint: Endpoint,
        response: HttpResponse,
    ) -> Result<(u16, ResponseBody), PortalError> {
        let status = response.status;
        let Some(body) = ResponseBody::from_bytes(response.body) else {
            return Err(PortalError::MalformedResponse {
                endpoint,
                what: "the reply was not UTF-8",
            });
        };
        tracing::debug!(
            portal.op = endpoint.id(),
            http.status = status,
            resp.body.len = body.len_for_log(),
            "response received"
        );
        if is_success(status) {
            return Ok((status, body));
        }
        Err(PortalError::from_status(
            endpoint,
            status,
            xml::error_info(body.as_str_on_wire()),
        ))
    }

    /// An `<Error>` element that arrived with a success status.
    ///
    /// In retail the `<Error>` attributes take precedence over the status;
    /// Eden keeps its own classification but must still notice one.
    fn check_error_element(endpoint: Endpoint, status: u16, text: &str) -> Result<(), PortalError> {
        match xml::error_info(text) {
            Some(info) => Err(PortalError::from_error_element(
                endpoint,
                status,
                Some(info),
            )),
            None => Ok(()),
        }
    }
}

/// Whether the login reply authenticated or asked for more.
enum LoginOutcome {
    Authenticated,
    SecondFactor(AuthType),
}

/// A `<Session>` Eden can splice into `Authorization: Arena <session>` and
/// endpoint #6's query: non-empty, and printable ASCII with no space.
///
/// The content arrives untrimmed and is server text, so a CR/LF in it would
/// be a header of the server's choosing. Nothing is trimmed here either: a
/// padded session is refused, not repaired. The session's own format is
/// deliberately not checked.
/// Whether endpoint #6's token can go into the browser URL's query as it is:
/// not empty, and only characters a query value may hold without starting
/// another parameter (`&`) or a fragment (`#`), or breaking the URL (space,
/// control, quote, angle bracket and the like). The token's own alphabet is
/// not known, so nothing a query value may carry is refused.
fn usable_link_token(text: &str) -> bool {
    !text.is_empty()
        && text.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'-' | b'.'
                        | b'_'
                        | b'~'
                        | b'%'
                        | b'!'
                        | b'$'
                        | b'\''
                        | b'('
                        | b')'
                        | b'*'
                        | b'+'
                        | b','
                        | b';'
                        | b'='
                        | b':'
                        | b'@'
                        | b'/'
                        | b'?'
                )
        })
}

fn usable_session(text: &str) -> Option<SessionId> {
    let usable = !text.is_empty() && text.bytes().all(|b| matches!(b, 0x21..=0x7e));
    usable.then(|| SessionId::new(text.to_owned()))
}

const fn is_success(status: u16) -> bool {
    status >= 200 && status < 300
}

const fn operation_deadline(endpoint: Endpoint) -> PortalError {
    PortalError::DeadlineElapsed {
        endpoint,
        scope: DeadlineScope::Operation,
        // The operation budget is not a phase of one request; `Overall` is
        // the honest answer and never a guess at which phase was running.
        phase: eden_network::http::TimeoutPhase::Overall,
    }
}

/// `EDEN-1301` and `EDEN-1303` only; see the module docs for why not
/// `EDEN-1302`, `EDEN-1304` or `EDEN-1305`.
fn is_retryable(err: &PortalError) -> bool {
    matches!(
        err,
        PortalError::Unreachable { .. }
            | PortalError::DeadlineElapsed {
                scope: DeadlineScope::Request,
                ..
            }
    )
}

/// 2 s, 4 s, 8 s, 16 s. Doubling, capped by the operation budget rather than
/// by a second constant.
fn backoff_for(attempt: u32) -> Duration {
    let shift = attempt.saturating_sub(1).min(16);
    BACKOFF_BASE
        .checked_mul(1u32.checked_shl(shift).unwrap_or(u32::MAX))
        .unwrap_or(OPERATION_BUDGET)
}

/// The status a classified error carries, where it carries one.
const fn status_of(err: &PortalError) -> Option<u16> {
    match err {
        PortalError::ServiceError { status, .. }
        | PortalError::RefusedWithoutDetail { status, .. } => Some(*status),
        PortalError::EndpointNotFound { .. } => Some(404),
        PortalError::RateLimited { .. } => Some(429),
        _ => None,
    }
}

// The remaining tests live in `crate::tests`, which owns the transport
// double; this module's own tests are the ones that need no double.
#[cfg(test)]
mod tests {
    use super::{BACKOFF_BASE, MAX_ATTEMPTS, OPERATION_BUDGET, PER_REQUEST_BUDGET, backoff_for};
    use core::time::Duration;

    #[test]
    fn the_request_and_operation_budgets_are_ten_and_sixty_seconds() {
        // If 30 s ever appears here, it is either retail's WinHTTP default (a fact
        // about retail) or EDEN-1304's backoff. Neither is Eden's deadline.
        assert_eq!(PER_REQUEST_BUDGET, Duration::from_secs(10));
        // Seconds on purpose: the assertion is against the stated number, spelled the same way.
        let sixty = Duration::from_secs(60);
        assert_eq!(OPERATION_BUDGET, sixty);
    }

    #[test]
    fn the_operation_budget_is_chosen_to_bind() {
        // The budget arithmetic: five 10 s attempts plus their
        // backoff exhaust 60 s, so the `min` is load-bearing rather than
        // decorative. If either constant moves and this stops holding, the
        // operation-budget tests below stop testing anything.
        let mut spent = Duration::ZERO;
        for attempt in 1..=MAX_ATTEMPTS {
            spent = spent.saturating_add(PER_REQUEST_BUDGET);
            if attempt < MAX_ATTEMPTS {
                spent = spent.saturating_add(backoff_for(attempt));
            }
        }
        assert!(
            spent > OPERATION_BUDGET,
            "a full retry run costs {spent:?}, which fits inside {OPERATION_BUDGET:?} -- \
             the operation budget would never fire"
        );
    }

    #[test]
    fn the_backoff_doubles_and_never_overflows() {
        assert_eq!(backoff_for(1), BACKOFF_BASE);
        assert_eq!(backoff_for(2), Duration::from_secs(4));
        assert_eq!(backoff_for(3), Duration::from_secs(8));
        assert_eq!(backoff_for(4), Duration::from_secs(16));
        // Well past any attempt count this crate can reach: the property is
        // that it returns rather than panicking.
        let _ = backoff_for(u32::MAX);
    }
}
