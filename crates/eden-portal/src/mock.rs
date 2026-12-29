//! An in-process stand-in for the portal: a stateful fake webgate that
//! answers Leg A's six endpoints, so a sign-in runs end to end with no
//! socket, no TLS and no host of the game's servers.
//!
//! # What it is for
//!
//! `crate::double::FakeTransport` is a *scripted* double: each test says what
//! the next reply is. That is the right instrument for this crate's own
//! assertions and the wrong one for a caller driving a UI, which needs a
//! server that *reacts*: a wrong password is refused, a right one is not, a
//! second factor is asked for and checked, the account list is the account's.
//! [`MockWebgate`] is that server, and [`MockWebgate::client`] hands out the
//! same [`LivePortalClient`] [`crate::bootstrap()`] builds, so everything above
//! it runs the production [`crate::PortalClient`] unchanged. A caller names
//! only `eden-portal` and `eden-core` types — never `eden-network`.
//!
//! # Where its replies come from
//!
//! | Reply | Source |
//! |---|---|
//! | success bodies wrapped in `<Reply>` | the server's shape for #1 |
//! | a refusal as a top-level `<Error code="11" server="1014" module="8008" line="207"/>`, HTTP 400 | the server's reply on #2 |
//! | element names | the ones the client reads |
//! | the same refusal for a wrong OTP, an unknown alias, a missing session | **the mock's own choice**; the server's replies are not known |
//!
//! The element *set* is the minimum the client reads;
//! the live server sends more (OpenTyria's `webgate.py` shows `<UserCenter>`,
//! `<Reply type="array">` and friends), and [`MockWebgate::with_extra_elements`]
//! adds that noise so a scanner that only works on the minimum is caught.
//!
//! **A stand-in**: beyond the rows above, how the real portal behaves is not
//! known.
//!
//! # Faults
//!
//! [`MockWebgate::fail_next`] makes the next request to one endpoint fail
//! once. A client from [`MockWebgate::client`] runs on the real clock, so the
//! two *retried* faults ([`MockFault::Unreachable`], [`MockFault::Silent`])
//! cost the real backoff (2 s, 4 s, …) per retry — fail them once, or use
//! the non-retried ones, in anything interactive.
//!
//! Eden-original. No distribution-restricted material; OpenTyria
//! (Unlicense) is cited above only for the shape of the extra elements.

use core::fmt;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use eden_network::http::{
    HostOverride, HttpRequest, HttpResponse, HttpTransport, NetworkError, TimeoutPhase,
};

use crate::bootstrap::{LivePortalClient, bootstrap_with_transport};
use crate::creds::{self, AccountAlias, GameToken, LoginName, OtpCode, Password, UserId};
use crate::endpoint::{ALL_ENDPOINTS, Endpoint, HostConfig};
use crate::error::AuthType;
use crate::xml;

/// The portal's refusal.
const REFUSAL: &str = "<Error code=\"11\" server=\"1014\" module=\"8008\" line=\"207\"/>";

/// The spawned-mode prefix, stripped so both host configurations route.
const SPAWNED_PREFIX: &str = "/Spawned/WebGate";

/// The host [`MockWebgate::client`] configures. Loopback, so that nothing the
/// client builds can name a host of the game's servers.
const MOCK_HOST: &str = "127.0.0.1";

/// One portal account the mock knows.
pub struct MockAccount {
    login: LoginName,
    password: Password,
    second_factor: Option<(AuthType, OtpCode)>,
    aliases: Vec<AccountAlias>,
    user_id: String,
    game_token: String,
}

/// Opaque: every field is a credential or an identifier.
impl fmt::Debug for MockAccount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MockAccount { .. }")
    }
}

impl MockAccount {
    /// An account with one `gw1` alias and no second factor.
    ///
    /// `user_id` and `game_token` are the **text** the mock serves in
    /// `<UserId>` and `<Token>`; [`None`] if either would not parse
    /// (`xml::parse_guid`). Use sentinel values only.
    #[must_use]
    pub fn new(
        login: LoginName,
        password: Password,
        user_id: &str,
        game_token: &str,
    ) -> Option<Self> {
        xml::parse_guid(user_id)?;
        xml::parse_guid(game_token)?;
        Some(Self {
            login,
            password,
            second_factor: None,
            aliases: vec![AccountAlias::new("MockAlias".to_owned())],
            user_id: user_id.to_owned(),
            game_token: game_token.to_owned(),
        })
    }

    /// Requires a second factor: login answers `<AuthType>`, and
    /// `upgrade_login.xml` accepts exactly `code`.
    #[must_use]
    pub fn with_second_factor(mut self, method: AuthType, code: OtpCode) -> Self {
        self.second_factor = Some((method, code));
        self
    }

    /// Replaces the `gw1` aliases. Zero, one and many drive the client's
    /// three arms.
    #[must_use]
    pub fn with_aliases(mut self, aliases: Vec<AccountAlias>) -> Self {
        self.aliases = aliases;
        self
    }

    /// The `UserId` a sign-in against this account produces — the bytes
    /// `AUTH_CMSG` 56 field 2 carries, for a mock *auth* server to key on.
    #[must_use]
    pub fn user_id_on_wire(&self) -> UserId {
        UserId::new(xml::parse_guid(&self.user_id).unwrap_or_default())
    }

    /// The `GameToken` a sign-in against this account produces — `AUTH_CMSG`
    /// 56 field 3.
    #[must_use]
    pub fn game_token_on_wire(&self) -> GameToken {
        GameToken::new(xml::parse_guid(&self.game_token).unwrap_or_default())
    }
}

/// A one-shot failure for [`MockWebgate::fail_next`].
///
/// In `eden-portal`'s vocabulary, so a caller need not name `eden-network`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum MockFault {
    /// The host could not be reached (`EDEN-1301`). Retried, with backoff.
    Unreachable,
    /// The TLS handshake failed (`EDEN-1302`). Not retried.
    TlsFailed,
    /// The host accepted and never answered (`EDEN-1303`). Retried.
    Silent,
    /// A completed exchange with this status and body — `503` for
    /// `EDEN-1304`, `429` for `EDEN-1305`, `200` with a truncated document
    /// for `EDEN-6201`, and so on.
    Reply {
        /// The HTTP status.
        status: u16,
        /// The body, verbatim.
        body: &'static str,
    },
}

/// Where one session is in the sign-in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Anonymous,
    AwaitingSecondFactor(usize),
    Authenticated(usize),
}

#[derive(Default)]
struct State {
    sessions: HashMap<String, Stage>,
    next_session: u32,
    faults: HashMap<Endpoint, MockFault>,
    requests: Vec<Endpoint>,
}

/// The fake webgate. See the module docs.
pub struct MockWebgate {
    accounts: Vec<MockAccount>,
    extra_elements: bool,
    state: Mutex<State>,
}

/// Opaque, for the reason `double::FakeTransport` is: a client derives
/// `Debug` over its transport, and this one holds credentials.
impl fmt::Debug for MockWebgate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MockWebgate { .. }")
    }
}

impl MockWebgate {
    /// A webgate serving `accounts`.
    #[must_use]
    pub fn new(accounts: Vec<MockAccount>) -> Arc<Self> {
        Arc::new(Self {
            accounts,
            extra_elements: false,
            state: Mutex::new(State::default()),
        })
    }

    /// The same, padding every success body with elements the client does
    /// not read, the way the live server's are padded.
    #[must_use]
    pub fn with_extra_elements(accounts: Vec<MockAccount>) -> Arc<Self> {
        Arc::new(Self {
            accounts,
            extra_elements: true,
            state: Mutex::new(State::default()),
        })
    }

    /// A portal client whose transport is this mock — the type
    /// [`crate::bootstrap()`] returns — on a loopback host configuration
    /// (`127.0.0.1`, spawned mode). Nothing is dialled, and because the
    /// configuration is loopback, nothing it produces names a host of the game's servers
    /// either: the account-site link a UI would hand the OS browser points at
    /// `http://127.0.0.1:6601`.
    #[must_use]
    pub fn client(self: &Arc<Self>) -> LivePortalClient {
        let transport: Arc<dyn HttpTransport> = Arc::<Self>::clone(self);
        // A literal, not server text: the property `from_config` guards.
        let loopback = HostOverride::from_config(MOCK_HOST.to_owned());
        bootstrap_with_transport(transport, HostConfig::spawned_dev(loopback, None))
    }

    /// Fails the next request to `endpoint` once with `fault`.
    pub fn fail_next(&self, endpoint: Endpoint, fault: MockFault) {
        self.state().faults.insert(endpoint, fault);
    }

    /// Every request received, in order, as endpoint identities.
    #[must_use]
    pub fn requests(&self) -> Vec<Endpoint> {
        self.state().requests.clone()
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn reply(&self, status: u16, elements: &str) -> HttpResponse {
        let extra = if self.extra_elements {
            "\t<UserCenter>1</UserCenter>\n\t<Parts/>\n\t<EmailVerified>1</EmailVerified>\n"
        } else {
            ""
        };
        HttpResponse {
            status,
            body: format!("<Reply>\n{elements}{extra}</Reply>\n").into_bytes(),
        }
    }

    fn refusal() -> HttpResponse {
        HttpResponse {
            status: 400,
            body: REFUSAL.as_bytes().to_vec(),
        }
    }

    /// `401` with no body: an unknown or missing session. The mock's own
    /// choice, matching OpenTyria's `webgate.py`.
    fn unauthorised() -> HttpResponse {
        HttpResponse {
            status: 401,
            body: Vec::new(),
        }
    }

    fn session_of(&self, req: &HttpRequest<'_>) -> Option<(String, Stage)> {
        let (_, value) = req
            .headers
            .iter()
            .find(|(name, _)| *name == "Authorization")?;
        let session = value.as_str_on_wire().ok()?.strip_prefix("Arena ")?;
        let stage = *self.state().sessions.get(session)?;
        Some((session.to_owned(), stage))
    }

    fn set_stage(&self, session: &str, stage: Stage) {
        self.state().sessions.insert(session.to_owned(), stage);
    }

    fn user_id_reply(&self, account: &MockAccount) -> HttpResponse {
        self.reply(
            200,
            &format!(
                "\t<UserId>{}</UserId>\n\t<ExpiresIn>3600</ExpiresIn>\n",
                account.user_id
            ),
        )
    }

    fn session_create(&self) -> HttpResponse {
        let session = {
            let mut state = self.state();
            state.next_session = state.next_session.wrapping_add(1);
            let session = format!("MOCK-SESSION-{:08}", state.next_session);
            state.sessions.insert(session.clone(), Stage::Anonymous);
            session
        };
        self.reply(200, &format!("\t<Session>{session}</Session>\n"))
    }

    fn users_login(&self, req: &HttpRequest<'_>, body: &str) -> HttpResponse {
        let Some((session, _)) = self.session_of(req) else {
            return Self::unauthorised();
        };
        let (Some(name), Some(password), Some("Portal"), Some("gw1")) = (
            xml::element(body, "LoginName"),
            xml::element(body, "Password"),
            xml::element(body, "Provider"),
            xml::element(body, "GameCode"),
        ) else {
            return Self::refusal();
        };
        let Some(index) = self.accounts.iter().position(|a| {
            a.login.matches_on_wire(name) && creds::password_matches_on_wire(&a.password, password)
        }) else {
            return Self::refusal();
        };
        let Some(account) = self.accounts.get(index) else {
            return Self::refusal();
        };
        if let Some((method, _)) = &account.second_factor {
            self.set_stage(&session, Stage::AwaitingSecondFactor(index));
            return self.reply(200, &format!("\t<AuthType>{method}</AuthType>\n"));
        }
        self.set_stage(&session, Stage::Authenticated(index));
        self.user_id_reply(account)
    }

    fn login_upgrade(&self, req: &HttpRequest<'_>, body: &str) -> HttpResponse {
        let Some((session, Stage::AwaitingSecondFactor(index))) = self.session_of(req) else {
            return Self::unauthorised();
        };
        let Some(account) = self.accounts.get(index) else {
            return Self::refusal();
        };
        let accepted = match (&account.second_factor, xml::element(body, "Otp")) {
            (Some((_, code)), Some(sent)) => creds::otp_matches_on_wire(code, sent),
            _ => false,
        };
        if !accepted {
            return Self::refusal();
        }
        self.set_stage(&session, Stage::Authenticated(index));
        self.user_id_reply(account)
    }

    fn authenticated(&self, req: &HttpRequest<'_>) -> Option<&MockAccount> {
        match self.session_of(req)? {
            (_, Stage::Authenticated(index)) => self.accounts.get(index),
            _ => None,
        }
    }

    fn account_list(&self, req: &HttpRequest<'_>) -> HttpResponse {
        let Some(account) = self.authenticated(req) else {
            return Self::unauthorised();
        };
        let mut rows = String::new();
        for alias in &account.aliases {
            rows.push_str("\t<Row>\n\t\t<GameCode>gw1</GameCode>\n\t\t<Alias>");
            rows.push_str(alias.as_str_for_chooser());
            rows.push_str("</Alias>\n\t</Row>\n");
        }
        self.reply(200, &rows)
    }

    fn account_token(&self, req: &HttpRequest<'_>, body: &str) -> HttpResponse {
        let Some(account) = self.authenticated(req) else {
            return Self::unauthorised();
        };
        let known = xml::element(body, "AccountAlias").is_some_and(|sent| {
            account
                .aliases
                .iter()
                .any(|a| a.as_str_for_chooser() == sent)
        });
        if !known {
            return Self::refusal();
        }
        self.reply(200, &format!("\t<Token>{}</Token>\n", account.game_token))
    }

    fn magic_token(&self, req: &HttpRequest<'_>) -> HttpResponse {
        let session = req
            .query
            .and_then(|q| q.as_str_on_wire().ok())
            .and_then(|q| q.strip_prefix("session="))
            .and_then(|q| q.strip_suffix("&client_id=gw1_game"));
        let known = session.is_some_and(|s| self.state().sessions.contains_key(s));
        if known {
            self.reply(200, "\t<token>MOCK-MAGIC-TOKEN</token>\n")
        } else {
            Self::unauthorised()
        }
    }
}

impl HttpTransport for MockWebgate {
    fn execute(&self, req: &HttpRequest<'_>) -> Result<HttpResponse, NetworkError> {
        let path = req.path.strip_prefix(SPAWNED_PREFIX).unwrap_or(req.path);
        let Some(endpoint) = ALL_ENDPOINTS.into_iter().find(|e| e.path() == path) else {
            return Ok(HttpResponse {
                status: 404,
                body: Vec::new(),
            });
        };

        let fault = {
            let mut state = self.state();
            state.requests.push(endpoint);
            state.faults.remove(&endpoint)
        };
        match fault {
            Some(MockFault::Unreachable) => return Err(NetworkError::Connect),
            Some(MockFault::TlsFailed) => return Err(NetworkError::Tls),
            Some(MockFault::Silent) => {
                return Err(NetworkError::Timeout {
                    phase: TimeoutPhase::ReceiveHeaders,
                });
            }
            Some(MockFault::Reply { status, body }) => {
                return Ok(HttpResponse {
                    status,
                    body: body.as_bytes().to_vec(),
                });
            }
            None => {}
        }

        let body = req.body.as_str_on_wire().unwrap_or_default();
        let response = match endpoint {
            Endpoint::SessionCreate => self.session_create(),
            Endpoint::UsersLogin => self.users_login(req, body),
            Endpoint::LoginUpgrade => self.login_upgrade(req, body),
            Endpoint::AccountList => self.account_list(req),
            Endpoint::AccountToken => self.account_token(req, body),
            Endpoint::MagicToken => self.magic_token(req),
        };
        if response.body.len() > req.max_response_bytes {
            return Err(NetworkError::BodyTooLarge {
                limit: req.max_response_bytes,
            });
        }
        Ok(response)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use eden_core::error::Classify;

    use super::{MockAccount, MockFault, MockWebgate};
    use crate::creds::{AccountAlias, CreationFlags, LoginName, OtpCode, Password};
    use crate::endpoint::Endpoint;
    use crate::error::AuthType;
    use crate::flow::{Blocked, Progress, SignedIn};

    // Sentinels only.
    const EMAIL: &str = "sentinel@example.invalid";
    const PASSWORD: &str = "Xyzzy-P4ssw0rd-SENTINEL";
    const OTP: &str = "424242";
    const USER: &str = "FA520EE2-4419-4EB4-AE49-6E9ABE6EF24F";
    const TOKEN: &str = "D8B9BF5D-90B1-4CBD-9B76-88DA7BE763B6";

    fn account() -> MockAccount {
        MockAccount::new(
            LoginName::new(EMAIL.to_owned()),
            Password::new(PASSWORD.to_owned()),
            USER,
            TOKEN,
        )
        .expect("sentinel GUIDs parse")
    }

    fn sign_in(
        client: &mut crate::LivePortalClient,
        password: &str,
    ) -> Result<Progress, crate::PortalError> {
        client.sign_in(
            &LoginName::new(EMAIL.to_owned()),
            &Password::new(password.to_owned()),
            CreationFlags::default(),
        )
    }

    fn complete(progress: Progress) -> SignedIn {
        match progress {
            Progress::Complete(signed_in) => signed_in,
            Progress::Blocked(blocked) => panic!("expected a completed sign-in, got {blocked:?}"),
        }
    }

    #[test]
    fn a_sign_in_produces_the_accounts_own_guids_in_wire_order() {
        let webgate = MockWebgate::new(vec![account()]);
        let mut client = webgate.client();
        let signed_in = complete(sign_in(&mut client, PASSWORD).expect("signs in"));

        let expected = account();
        assert_eq!(
            signed_in.user_id.as_bytes_on_wire(),
            expected.user_id_on_wire().as_bytes_on_wire()
        );
        assert_eq!(
            signed_in.game_token.as_bytes_on_wire(),
            expected.game_token_on_wire().as_bytes_on_wire()
        );
        // The bytes a mock auth server keys on: the client's layout.
        assert_eq!(
            expected.game_token_on_wire().as_bytes_on_wire(),
            &[
                0x5d, 0xbf, 0xb9, 0xd8, 0xb1, 0x90, 0xbd, 0x4c, 0x9b, 0x76, 0x88, 0xda, 0x7b, 0xe7,
                0x63, 0xb6
            ]
        );
        assert_eq!(
            webgate.requests(),
            vec![
                Endpoint::SessionCreate,
                Endpoint::UsersLogin,
                Endpoint::AccountList,
                Endpoint::AccountToken,
            ]
        );
    }

    #[test]
    fn a_wrong_password_is_refused_and_the_next_attempt_can_succeed() {
        let webgate = MockWebgate::new(vec![account()]);
        let mut client = webgate.client();
        let err = sign_in(&mut client, "wrong").expect_err("refused");
        assert_eq!(err.code(), "EDEN-3201");
        complete(sign_in(&mut client, PASSWORD).expect("the retry signs in"));
    }

    #[test]
    fn a_second_factor_is_asked_for_checked_and_re_prompted() {
        let webgate = MockWebgate::new(vec![
            account().with_second_factor(AuthType::Totp, OtpCode::new(OTP.to_owned())),
        ]);
        let mut client = webgate.client();
        let progress = sign_in(&mut client, PASSWORD).expect("asks for a code");
        assert!(matches!(
            progress,
            Progress::Blocked(Blocked::SupplySecondFactor {
                method: AuthType::Totp
            })
        ));

        let err = client
            .submit_second_factor(&OtpCode::new("000000".to_owned()), false)
            .expect_err("a wrong code is refused");
        assert_eq!(err.code(), "EDEN-3205");

        complete(
            client
                .submit_second_factor(&OtpCode::new(OTP.to_owned()), false)
                .expect("the right code signs in"),
        );
    }

    #[test]
    fn many_aliases_ask_for_a_choice_and_zero_is_3206() {
        let aliases = vec![
            AccountAlias::new("First".to_owned()),
            AccountAlias::new("Second".to_owned()),
        ];
        let webgate = MockWebgate::new(vec![account().with_aliases(aliases)]);
        let mut client = webgate.client();
        let progress = sign_in(&mut client, PASSWORD).expect("asks for a choice");
        assert!(matches!(
            progress,
            Progress::Blocked(Blocked::ChooseGameAccount { count: 2 })
        ));
        complete(client.choose_account(1).expect("the choice signs in"));

        let webgate = MockWebgate::new(vec![account().with_aliases(vec![])]);
        let err = sign_in(&mut webgate.client(), PASSWORD).expect_err("no game account");
        assert_eq!(err.code(), "EDEN-3206");
    }

    #[test]
    fn each_fault_classifies_and_fires_once() {
        let cases = [
            (Endpoint::SessionCreate, MockFault::TlsFailed, "EDEN-1302"),
            (
                Endpoint::UsersLogin,
                MockFault::Reply {
                    status: 503,
                    body: "",
                },
                "EDEN-1304",
            ),
            (
                Endpoint::UsersLogin,
                MockFault::Reply {
                    status: 429,
                    body: "",
                },
                "EDEN-1305",
            ),
            (
                Endpoint::AccountToken,
                MockFault::Reply {
                    status: 200,
                    body: "<Reply>\n\t<Token>D8B9BF5D-90B1",
                },
                "EDEN-6201",
            ),
        ];
        for (endpoint, fault, code) in cases {
            let webgate = MockWebgate::new(vec![account()]);
            let mut client = webgate.client();
            webgate.fail_next(endpoint, fault);
            let err = sign_in(&mut client, PASSWORD).expect_err("the fault fails the sign-in");
            assert_eq!(err.code(), code, "{endpoint} {fault:?}");
            complete(sign_in(&mut client, PASSWORD).expect("one-shot: the retry signs in"));
        }
    }

    #[test]
    fn the_live_servers_extra_elements_change_nothing() {
        let webgate = MockWebgate::with_extra_elements(vec![account()]);
        complete(sign_in(&mut webgate.client(), PASSWORD).expect("signs in"));
    }

    #[test]
    fn the_account_site_link_needs_the_session_the_mock_issued() {
        let webgate = MockWebgate::new(vec![account()]);
        let mut client = webgate.client();
        complete(sign_in(&mut client, PASSWORD).expect("signs in"));
        let url = client
            .account_site_link()
            .expect("a known session gets a link");
        assert_eq!(url.to_string(), "[redacted]");
        // What a UI would hand the OS browser stays on this machine.
        assert!(
            url.as_str_for_test()
                .starts_with("http://127.0.0.1:6601/login?token=MOCK-MAGIC-TOKEN&")
        );
    }

    #[test]
    fn nothing_the_mock_renders_carries_a_sentinel() {
        let webgate = MockWebgate::new(vec![
            account().with_second_factor(AuthType::Sms, OtpCode::new(OTP.to_owned())),
        ]);
        let client = webgate.client();
        for rendered in [
            format!("{webgate:?}"),
            format!("{client:?}"),
            format!("{:?}", account()),
        ] {
            for needle in [EMAIL, PASSWORD, OTP, USER, TOKEN, "MOCK-SESSION"] {
                assert!(!rendered.contains(needle), "{rendered}");
            }
        }
        let _: Arc<MockWebgate> = webgate;
    }

    #[test]
    fn an_unparseable_guid_is_refused_at_construction() {
        assert!(
            MockAccount::new(
                LoginName::new(EMAIL.to_owned()),
                Password::new(PASSWORD.to_owned()),
                "not-a-guid",
                TOKEN,
            )
            .is_none()
        );
    }
}
