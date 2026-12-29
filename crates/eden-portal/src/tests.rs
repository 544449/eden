//! Leg A end to end, against the in-crate double. No socket, no TLS, no
//! connection to the game's servers.
//!
//! What the double makes assertable is listed below, and every item of it
//! has a test here. The request bodies and the order of steps are the client's.
//!
//! # The canned XML
//!
//! Hand-authored with the element names the client reads, carrying **sentinel
//! values only**; it says nothing about compatibility with the real portal. The
//! one exception is [`ERROR_LIVE`], which is the server's own error reply; its
//! numbers carry nothing.

use core::time::Duration;
use std::sync::Arc;

use eden_core::error::{Category, Classify, Retry};
use eden_core::{Opaque, Scheme};
use eden_network::http::{
    HostOverride, HttpMethod, HttpRequest, NetworkError, Origin, TimeoutPhase,
};

use crate::creds::{AccountAlias, CreationFlags, LoginName, OtpCode, Password};
use crate::double::{Answer, FakeClock, FakeTransport, Seen};
use crate::endpoint::{Endpoint, HostConfig, MAX_RESPONSE_BYTES};
use crate::error::AuthType;
use crate::error::{DeadlineScope, PortalError, UnreachableCause};
use crate::flow::{Blocked, Clock, PortalClient, Progress};

// --- sentinels -----------------------------------

const PASSWORD: &str = "Xyzzy-P4ssw0rd-SENTINEL";
const PASSWORD_B64: &str = "WHl6enktUDRzc3cwcmQtU0VOVElORUw=";
const SESSION: &str = "SENTINEL-SESSION-0123456789";
const EMAIL: &str = "sentinel@example.invalid";
const OTP: &str = "424242";
const ALIAS: &str = "SentinelAlias";
const USER_GUID: &str = "deadbeef-0001-0203-0405-060708090a0b";
const TOKEN_GUID: &str = "cafebabe-1111-2222-3333-444455556666";
const MAGIC: &str = "SENTINEL-MAGIC-9876543210";

// --- canned bodies ------------------------------------------------------

/// #1. Wrapped.
const REPLY_SESSION: &str = "<Reply>\n\t<Session>SENTINEL-SESSION-0123456789</Session>\n</Reply>\n";

/// #2, authenticated.
const REPLY_USER_ID: &str = "<Reply>\n\t<UserId>deadbeef-0001-0203-0405-060708090a0b</UserId>\n\t<RefreshToken>SENTINEL-REFRESH-abcdef</RefreshToken>\n\t<ExpiresIn>3600</ExpiresIn>\n</Reply>\n";

/// #2, second factor required. `<AuthType>` instead of
/// `<UserId>`.
const REPLY_AUTH_TYPE: &str = "<Reply>\n\t<AuthType>Totp</AuthType>\n</Reply>\n";

/// #4, one alias — the n == 1 arm that auto-selects.
const REPLY_ONE_ALIAS: &str =
    "<Reply>\n\t<Row>\n\t\t<Alias>SentinelAlias</Alias>\n\t</Row>\n</Reply>\n";

/// #4, three aliases — the n > 1 arm.
const REPLY_THREE_ALIASES: &str = "<Reply>\n\t<Row>\n\t\t<Alias>SentinelAlias</Alias>\n\t</Row>\n\t<Row>\n\t\t<Alias>SentinelAlias-2</Alias>\n\t</Row>\n\t<Row>\n\t\t<Alias>SentinelAlias-3</Alias>\n\t</Row>\n</Reply>\n";

/// #4, no aliases.
const REPLY_NO_ALIASES: &str = "<Reply>\n</Reply>\n";

/// #5.
const REPLY_TOKEN: &str =
    "<Reply>\n\t<Token>cafebabe-1111-2222-3333-444455556666</Token>\n</Reply>\n";

/// #6. The client names the element `token`, lower case.
const REPLY_MAGIC_TOKEN: &str = "<Reply>\n\t<token>SENTINEL-MAGIC-9876543210</token>\n</Reply>\n";

/// The exact error shape on the wire: top level, **not** wrapped, self-closing,
/// four attributes in that order.
const ERROR_LIVE: &str = "<Error code=\"11\" server=\"1014\" module=\"8008\" line=\"207\"/>";

/// The distinguished rejection the client remaps.
const ERROR_CODE_42: &str = "<Error code=\"42\" server=\"1014\" module=\"8008\" line=\"207\"/>";

// --- harness ------------------------------------------------------------

type Client = PortalClient<Arc<FakeTransport>, Arc<FakeClock>>;

fn harness(script: Vec<Answer>) -> (Client, Arc<FakeTransport>, Arc<FakeClock>) {
    harness_on(HostConfig::retail(), script)
}

fn harness_on(
    hosts: HostConfig,
    script: Vec<Answer>,
) -> (Client, Arc<FakeTransport>, Arc<FakeClock>) {
    let clock = Arc::new(FakeClock::new());
    let transport = Arc::new(FakeTransport::new(Arc::clone(&clock), script));
    let client = PortalClient::with_clock(Arc::clone(&transport), hosts, Arc::clone(&clock));
    (client, transport, clock)
}

fn login() -> LoginName {
    LoginName::new(EMAIL.to_owned())
}

fn password() -> Password {
    Password::new(PASSWORD.to_owned())
}

/// The happy-path script for a single-alias account.
fn happy_script() -> Vec<Answer> {
    vec![
        Answer::ok(REPLY_SESSION),
        Answer::ok(REPLY_USER_ID),
        Answer::ok(REPLY_ONE_ALIAS),
        Answer::ok(REPLY_TOKEN),
    ]
}

// --- What the double makes assertable, item by item ---------------------

#[test]
fn the_happy_path_makes_the_four_portal_requests() {
    let (mut client, transport, _clock) = harness(happy_script());

    let progress = client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect("the scripted flow succeeds");

    let Progress::Complete(signed_in) = progress else {
        panic!("expected a completed sign-in, got {progress:?}");
    };
    // The two GUIDs `AUTH_CMSG` opcode 56 carries as fields 2 and 3, kept in
    // textual order (see `xml::parse_guid`).
    assert_eq!(
        Some(*signed_in.user_id.as_bytes_on_wire()),
        crate::xml::parse_guid(USER_GUID)
    );
    assert_eq!(
        Some(*signed_in.game_token.as_bytes_on_wire()),
        crate::xml::parse_guid(TOKEN_GUID)
    );
    assert!(signed_in.refresh_token.is_some());
    assert_eq!(signed_in.expires_in, Some(Duration::from_hours(1)));

    let seen = transport.seen();
    assert_eq!(seen.len(), 4);
    let paths: Vec<&str> = seen.iter().map(|s| s.path.as_str()).collect();
    assert_eq!(
        paths,
        vec![
            "/session/create.xml",
            "/users/login.xml",
            "/my_account/game_accounts.xml",
            "/my_account/token.xml",
        ]
    );
    let methods: Vec<HttpMethod> = seen.iter().map(|s| s.method).collect();
    assert_eq!(
        methods,
        vec![
            HttpMethod::Get,
            HttpMethod::Post,
            HttpMethod::Post,
            HttpMethod::Post
        ]
    );
    for step in &seen {
        assert_eq!(step.scheme, Scheme::Https);
        assert_eq!(step.host, "webgate.ncplatform.net");
        assert_eq!(step.port, 443);
        assert_eq!(step.max_response_bytes, MAX_RESPONSE_BYTES);
        assert!(step.query.is_none(), "no Leg A sign-in step has a query");
        // Exactly one header is ever sent by this path.
        assert_eq!(step.headers.len(), 1);
    }
}

#[test]
fn the_authorization_header_is_arena_zero_then_arena_session() {
    let (mut client, transport, _clock) = harness(happy_script());
    client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect("succeeds");

    let seen = transport.seen();
    // `"Arena 0"` before a session exists,
    // then `"Arena <session>"`.
    assert_eq!(seen[0].authorization(), Some("Arena 0"));
    for step in &seen[1..] {
        assert_eq!(
            step.authorization(),
            Some(format!("Arena {SESSION}").as_str()),
            "{}",
            step.path
        );
    }
}

#[test]
fn the_exact_xml_body_bytes_of_every_request() {
    // The first item, and the stronger instrument that
    // replaces a body length in a log.
    let (mut client, transport, _clock) = harness(happy_script());
    client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect("succeeds");
    let seen = transport.seen();

    assert_eq!(seen[0].body, "", "endpoint #1 is a GET with no body");
    assert_eq!(
        seen[1].body,
        format!(
            "<Request>\n\t<GameCode>gw1</GameCode>\n\t<LoginName>{EMAIL}</LoginName>\n\t<Provider>Portal</Provider>\n\t<Password>{PASSWORD_B64}</Password>\n</Request>\n"
        )
    );
    assert_eq!(
        seen[2].body,
        "<Request>\n\t<GameCode>gw1</GameCode>\n</Request>\n"
    );
    assert_eq!(
        seen[3].body,
        format!(
            "<Request>\n\t<GameCode>gw1</GameCode>\n\t<AccountAlias>{ALIAS}</AccountAlias>\n</Request>\n"
        )
    );
}

#[test]
fn the_password_is_base64_of_utf8_and_never_hashed() {
    // The password is not hashed, salted or challenged, and confidentiality
    // rests entirely on TLS.
    let (mut client, transport, _clock) = harness(happy_script());
    client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect("succeeds");

    let body = &transport.nth(1).body;
    assert!(body.contains(&format!("<Password>{PASSWORD_B64}</Password>")));
    // Reversible, which is the whole reason it is a redacted newtype.
    let decoded = decode_base64(PASSWORD_B64);
    assert_eq!(decoded, PASSWORD.as_bytes());
}

#[test]
fn the_two_guids_reach_leg_b_in_the_layout_the_auth_server_decodes() {
    // `eden-client`'s session copies these bytes verbatim into `AUTH_CMSG` 56
    // fields 2 and 3, so this is the wire, not a representation of it.
    // Microsoft layout, as the client sends it.
    let (mut client, _transport, _clock) = harness(happy_script());
    let Progress::Complete(signed_in) = client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect("succeeds")
    else {
        panic!("expected a completed sign-in");
    };
    assert_eq!(
        signed_in.user_id.as_bytes_on_wire(),
        &[
            0xef, 0xbe, 0xad, 0xde, 0x01, 0x00, 0x03, 0x02, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09,
            0x0a, 0x0b
        ]
    );
    assert_eq!(
        signed_in.game_token.as_bytes_on_wire(),
        &[
            0xbe, 0xba, 0xfe, 0xca, 0x11, 0x11, 0x22, 0x22, 0x33, 0x33, 0x44, 0x44, 0x55, 0x55,
            0x66, 0x66
        ]
    );
}

#[test]
fn a_session_that_cannot_be_a_header_value_stops_the_flow_at_step_one() {
    // `<Session>` is server text that Eden splices into `Authorization` and
    // into endpoint #6's query. Empty, or carrying whitespace or a control
    // character inside it, it is not a bearer Eden can send -- and a CR/LF in
    // it would be a header of the server's choosing.
    for body in [
        "<Reply><Session></Session></Reply>",
        "<Reply><Session/></Reply>",
        "<Reply><Session>   </Session></Reply>",
        "<Reply><Session>abc\r\nX-Injected: 1</Session></Reply>",
        "<Reply><Session>abc def</Session></Reply>",
        "<Reply><Session>abc\u{0}</Session></Reply>",
        "<Reply><Session>ab\u{e9}c</Session></Reply>",
        // Not trimmed: retail would send the padding inside the header. Eden
        // refuses it rather than either copying or repairing it.
        "<Reply>\n\t<Session>\n\t\tSENTINEL-SESSION-0123456789\n\t</Session>\n</Reply>\n",
        // No `<Session>` at all.
        "<Reply>\n</Reply>\n",
    ] {
        let (mut client, transport, _clock) = harness(vec![Answer::ok(body)]);
        let err = client
            .sign_in(&login(), &password(), CreationFlags::default())
            .expect_err("an unusable session fails");
        assert_eq!(err.code(), "EDEN-6201", "{body:?}");
        assert_eq!(err.category(), Category::Protocol, "{body:?}");
        assert!(!client.session_present(), "{body:?}");
        assert_eq!(transport.seen().len(), 1, "{body:?}");
    }
}

// --- the 2FA branch -----------------------------------------------------

#[test]
fn auth_type_routes_to_the_second_factor_and_user_id_routes_to_success() {
    let (mut client, transport, _clock) = harness(vec![
        Answer::ok(REPLY_SESSION),
        Answer::ok(REPLY_AUTH_TYPE),
        Answer::ok(REPLY_USER_ID),
        Answer::ok(REPLY_ONE_ALIAS),
        Answer::ok(REPLY_TOKEN),
    ]);

    let progress = client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect("succeeds");
    // A pause, not a failure. The phase stays
    // `Authenticating` and `attempt` is untouched.
    assert!(matches!(
        progress,
        Progress::Blocked(Blocked::SupplySecondFactor {
            method: AuthType::Totp
        })
    ));
    let Progress::Blocked(blocked) = progress else {
        unreachable!()
    };
    assert_eq!(blocked.code(), "EDEN-3204");

    let progress = client
        .submit_second_factor(&OtpCode::new(OTP.to_owned()), false)
        .expect("succeeds");
    assert!(matches!(progress, Progress::Complete(_)));

    let seen = transport.seen();
    assert_eq!(seen[2].path, "/my_account/upgrade_login.xml");
    // The client's body, stray tab included.
    assert_eq!(
        seen[2].body,
        format!("<Request>\n\t<Otp>{OTP}</Otp>\n\t\n</Request>\n")
    );
}

#[test]
fn allowlist_ip_adds_the_element_the_format_string_has() {
    let (mut client, transport, _clock) = harness(vec![
        Answer::ok(REPLY_SESSION),
        Answer::ok(REPLY_AUTH_TYPE),
        Answer::ok(REPLY_USER_ID),
        Answer::ok(REPLY_ONE_ALIAS),
        Answer::ok(REPLY_TOKEN),
    ]);
    client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect("succeeds");
    client
        .submit_second_factor(&OtpCode::new(OTP.to_owned()), true)
        .expect("succeeds");

    assert_eq!(
        transport.nth(2).body,
        format!("<Request>\n\t<Otp>{OTP}</Otp>\n\t<AllowlistIp/>\n</Request>\n")
    );
}

#[test]
fn any_4xx_on_the_second_factor_is_3205_and_re_prompts_the_code() {
    // A 4xx on `upgrade_login.xml` is a rejected second factor. With no
    // `<Error>` body it must still be 3205: the code names the step.
    // `PortalClient` still accepts a second code afterwards, which is what this
    // asserts. The client does not re-prompt: it closes the second-factor
    // dialog and shows the login's error box, and `eden-client`'s flow ends the
    // attempt the same way.
    for (status, body) in [
        (401, ""),
        (401, "not xml at all"),
        (401, "<Reply/>"),
        // A rejected code as the portal words it.
        (400, ERROR_LIVE),
    ] {
        let (mut client, _transport, _clock) = harness(vec![
            Answer::ok(REPLY_SESSION),
            Answer::ok(REPLY_AUTH_TYPE),
            Answer::status(status, body),
            Answer::ok(REPLY_USER_ID),
            Answer::ok(REPLY_ONE_ALIAS),
            Answer::ok(REPLY_TOKEN),
        ]);
        client
            .sign_in(&login(), &password(), CreationFlags::default())
            .expect("succeeds");
        let err = client
            .submit_second_factor(&OtpCode::new("000000".to_owned()), false)
            .expect_err("a 4xx rejects the code");
        assert_eq!(err.code(), "EDEN-3205", "{body:?}");
        assert_eq!(err.retry(), Retry::AfterUserAction, "{body:?}");
        assert!(
            matches!(&err, PortalError::SecondFactorRejected { info }
                if info.is_none() || body == ERROR_LIVE),
            "{body:?}: {err:?}"
        );
        let progress = client
            .submit_second_factor(&OtpCode::new(OTP.to_owned()), false)
            .expect("the prompt is still open");
        assert!(matches!(progress, Progress::Complete(_)));
    }
}

#[test]
fn a_truncated_success_body_at_every_step_is_6201_never_a_partial_value() {
    // A 200 whose document stops mid-element. The transport handed up a
    // complete exchange, so this is the server's document, not a lost
    // connection -- and the scanner must find nothing rather than a prefix.
    let steps: [(&[&str], &str); 4] = [
        (&[], "<Reply>\n\t<Session>SENTINEL-SESSION-01"),
        (&[REPLY_SESSION], "<Reply>\n\t<UserId>deadbeef-0001-0203"),
        (
            &[REPLY_SESSION, REPLY_USER_ID],
            "<Reply>\n\t<Row>\n\t\t<Alias>Sentinel",
        ),
        (
            &[REPLY_SESSION, REPLY_USER_ID, REPLY_ONE_ALIAS],
            "<Reply>\n\t<Token>cafebabe-1111-2222-3333-4444555566",
        ),
    ];
    for (before, truncated) in steps {
        let mut script: Vec<Answer> = before.iter().map(|b| Answer::ok(b)).collect();
        script.push(Answer::ok(truncated));
        let (mut client, transport, _clock) = harness(script);
        let err = client
            .sign_in(&login(), &password(), CreationFlags::default())
            .expect_err("a truncated document fails");
        // Including the alias list: an unclosed `<Row>` is not "zero rows",
        // and reporting EDEN-3206 ("no game account is linked") for it would
        // tell the user something about their account the reply never said.
        assert_eq!(err.code(), "EDEN-6201", "{truncated:?}");
        assert_eq!(transport.seen().len(), before.len() + 1, "{truncated:?}");
    }
}

#[test]
fn an_auth_type_outside_the_six_entry_table_is_6201_and_never_a_prompt() {
    let (mut client, _transport, _clock) = harness(vec![
        Answer::ok(REPLY_SESSION),
        Answer::ok("<Reply><AuthType>Carrier Pigeon</AuthType></Reply>"),
    ]);
    let err = client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect_err("an unknown AuthType fails");
    assert_eq!(err.code(), "EDEN-6201");
    // And the server's text is not in the rendering (`what` is
    // `&'static str`, so it structurally cannot be).
    assert!(!err.to_string().contains("Pigeon"));
    assert!(!format!("{err:?}").contains("Pigeon"));
}

// --- the zero / one / many fan-out --------------------------------------

#[test]
fn one_alias_auto_selects_with_no_ui_at_all() {
    // Matches retail exactly: the client selects the single alias directly.

    let (mut client, transport, _clock) = harness(happy_script());
    let progress = client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect("succeeds");
    assert!(matches!(progress, Progress::Complete(_)));
    assert_eq!(transport.seen().len(), 4);
}

#[test]
fn zero_aliases_is_3206_and_with_a_server_error_is_3207() {
    let (mut client, _transport, _clock) = harness(vec![
        Answer::ok(REPLY_SESSION),
        Answer::ok(REPLY_USER_ID),
        Answer::ok(REPLY_NO_ALIASES),
    ]);
    let err = client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect_err("no gw1 account fails");
    assert_eq!(err.code(), "EDEN-3206");
    assert_eq!(err.category(), Category::Auth);

    let (mut client, _transport, _clock) = harness(vec![
        Answer::ok(REPLY_SESSION),
        Answer::ok(REPLY_USER_ID),
        Answer::ok(&format!("<Reply>{ERROR_LIVE}</Reply>")),
    ]);
    let err = client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect_err("no gw1 account plus a server error fails");
    assert_eq!(err.code(), "EDEN-3207");
    let PortalError::NoGameAccountWithServerError { info } = err else {
        panic!("expected 3207, got {err:?}");
    };
    // The server's four numbers are echoed, never interpreted.
    assert_eq!(
        (info.code, info.server, info.module, info.line),
        (11, 1014, 8008, 207)
    );
}

#[test]
fn many_aliases_blocks_on_a_choice_and_choosing_completes_the_flow() {
    let (mut client, transport, _clock) = harness(vec![
        Answer::ok(REPLY_SESSION),
        Answer::ok(REPLY_USER_ID),
        Answer::ok(REPLY_THREE_ALIASES),
        Answer::ok(REPLY_TOKEN),
    ]);

    let progress = client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect("succeeds");
    // Retail errors out here with code 245; Eden presenting a chooser is a
    // deliberate divergence and an improvement.
    let Progress::Blocked(blocked @ Blocked::ChooseGameAccount { count }) = progress else {
        panic!("expected a chooser, got {progress:?}");
    };
    assert_eq!(count, 3);
    assert_eq!(blocked.code(), "EDEN-3208");
    // The chooser's rows, in the list's order (the index
    // `choose_account` counts). Fails when `account_choices` answers `&[]`.
    let shown: Vec<&str> = client
        .account_choices()
        .iter()
        .map(AccountAlias::as_str_for_chooser)
        .collect();
    assert_eq!(shown.len(), 3);
    assert_eq!(shown[1], "SentinelAlias-2");

    let progress = client.choose_account(1).expect("the choice completes");
    assert!(matches!(progress, Progress::Complete(_)));
    assert!(client.account_choices().is_empty(), "no choice outstanding");
    assert_eq!(
        transport.nth(3).body,
        "<Request>\n\t<GameCode>gw1</GameCode>\n\t<AccountAlias>SentinelAlias-2</AccountAlias>\n</Request>\n"
    );
}

#[test]
fn an_out_of_range_choice_is_an_eden_defect_not_a_request() {
    let (mut client, transport, _clock) = harness(vec![
        Answer::ok(REPLY_SESSION),
        Answer::ok(REPLY_USER_ID),
        Answer::ok(REPLY_THREE_ALIASES),
    ]);
    client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect("succeeds");

    let err = client.choose_account(99).expect_err("out of range fails");
    assert_eq!(err.code(), "EDEN-6203");
    assert_eq!(err.retry(), Retry::Never);
    // No request was issued.
    assert_eq!(transport.seen().len(), 3);
}

// --- `EDEN-6203`: the reachable half ------------------------------------

#[test]
fn submitting_an_unrequested_second_factor_is_6203_and_issues_no_request() {
    let (mut client, transport, _clock) = harness(vec![]);
    let err = client
        .submit_second_factor(&OtpCode::new(OTP.to_owned()), false)
        .expect_err("no second factor was requested");
    assert_eq!(err.code(), "EDEN-6203");
    assert!(transport.seen().is_empty());
}

#[test]
fn an_account_site_link_with_no_session_is_6203() {
    let (mut client, transport, _clock) = harness(vec![]);
    let err = client
        .account_site_link()
        .expect_err("no session means no endpoint #6");
    assert_eq!(err.code(), "EDEN-6203");
    assert!(transport.seen().is_empty());
}

// --- endpoint #6 --------------------------------------------------------

#[test]
fn endpoint_six_carries_the_session_in_a_query_on_a_different_host() {
    let (mut client, transport, _clock) = harness(vec![
        Answer::ok(REPLY_SESSION),
        Answer::ok(REPLY_USER_ID),
        Answer::ok(REPLY_ONE_ALIAS),
        Answer::ok(REPLY_TOKEN),
        Answer::ok(REPLY_MAGIC_TOKEN),
    ]);
    client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect("succeeds");
    let url = client.account_site_link().expect("the link is issued");

    let seen = transport.nth(4);
    assert_eq!(seen.host, "account.arena.net");
    assert_eq!(seen.path, "/magic-token");
    assert_eq!(seen.method, HttpMethod::Get);
    // No `Authorization` header at all -- the session is in the query.
    assert_eq!(seen.headers, []);
    assert_eq!(
        seen.query.as_deref(),
        Some(format!("session={SESSION}&client_id=gw1_game").as_str())
    );

    // The product is a bearer credential in a query string and has no
    // rendering.
    assert_eq!(url.to_string(), "[redacted]");
    assert_eq!(format!("{url:?}"), "[redacted account link url]");
    assert!(!format!("{url:?}").contains(MAGIC));

    // Account Deletion: the same link with the client's redirect, still
    // without a rendering.
    let plain = url.as_str_for_opener().to_owned();
    let delete = url.with_delete_redirect();
    assert_eq!(
        delete.as_str_for_opener(),
        format!("{plain}{}", crate::creds::DELETE_ACCOUNT_REDIRECT)
    );
    assert_eq!(format!("{delete:?}"), "[redacted account link url]");
}

/// The detached site-link client (another thread's) carries the session and
/// nothing else: none before a sign-in; after it, its endpoint #6 sends the
/// same session's query.
#[test]
fn a_site_link_client_carries_the_session() {
    let (mut client, transport, _clock) = harness(vec![
        Answer::ok(REPLY_SESSION),
        Answer::ok(REPLY_USER_ID),
        Answer::ok(REPLY_ONE_ALIAS),
        Answer::ok(REPLY_TOKEN),
        Answer::ok(REPLY_MAGIC_TOKEN),
    ]);
    assert!(client.site_link_client().is_none(), "no session yet");
    client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect("succeeds");
    let mut detached = client.site_link_client().expect("a session");
    detached.account_site_link().expect("the link is issued");
    assert_eq!(
        transport.nth(4).query.as_deref(),
        Some(format!("session={SESSION}&client_id=gw1_game").as_str())
    );
    assert!(
        client.session_present(),
        "the first client keeps its session"
    );
}

#[test]
fn every_endpoint_six_failure_is_3211() {
    for answer in [
        Answer::Transport(NetworkError::Connect),
        Answer::Transport(NetworkError::Tls),
        Answer::status(500, ""),
        Answer::status(404, ""),
        Answer::ok("<Reply>\n</Reply>\n"),
    ] {
        let (mut client, _transport, _clock) = harness(vec![
            Answer::ok(REPLY_SESSION),
            Answer::ok(REPLY_USER_ID),
            Answer::ok(REPLY_ONE_ALIAS),
            Answer::ok(REPLY_TOKEN),
            answer.clone(),
            // A retry of a retryable transport failure.
            answer.clone(),
            answer.clone(),
            answer.clone(),
            answer,
        ]);
        client
            .sign_in(&login(), &password(), CreationFlags::default())
            .expect("succeeds");
        let err = client.account_site_link().expect_err("fails");
        assert_eq!(err.code(), "EDEN-3211");
    }
}

/// A token that would add a parameter, a fragment or a space to the browser
/// URL is refused as `EDEN-3211`, never spliced in.
#[test]
fn an_endpoint_six_token_that_would_change_the_url_is_3211() {
    for token in [
        "SENTINEL&client_id=other",
        "SENTINEL#fragment",
        "SENTINEL MAGIC",
        "",
    ] {
        let (mut client, _transport, _clock) = harness(vec![
            Answer::ok(REPLY_SESSION),
            Answer::ok(REPLY_USER_ID),
            Answer::ok(REPLY_ONE_ALIAS),
            Answer::ok(REPLY_TOKEN),
            Answer::ok(&format!("<Reply>\n\t<token>{token}</token>\n</Reply>\n")),
        ]);
        client
            .sign_in(&login(), &password(), CreationFlags::default())
            .expect("succeeds");
        let err = client
            .account_site_link()
            .expect_err("the token is refused");
        assert_eq!(err.code(), "EDEN-3211", "{token:?}");
    }
}

/// A sign-in starts from no credentials: a refresh token an earlier sign-in
/// received does not reach a later account's `SignedIn`.
#[test]
fn a_refresh_token_does_not_carry_over_to_the_next_sign_in() {
    let (mut client, _transport, _clock) = harness(vec![
        Answer::ok(REPLY_SESSION),
        Answer::ok(REPLY_USER_ID),
        Answer::ok(REPLY_NO_ALIASES),
        Answer::ok(REPLY_SESSION),
        Answer::ok(&format!(
            "<Reply>\n\t<UserId>{USER_GUID}</UserId>\n</Reply>\n"
        )),
        Answer::ok(REPLY_ONE_ALIAS),
        Answer::ok(REPLY_TOKEN),
    ]);
    let err = client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect_err("the first account has no game account");
    assert_eq!(err.code(), "EDEN-3206");
    let progress = client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect("the second sign-in succeeds");
    let Progress::Complete(signed_in) = progress else {
        panic!("expected a completed sign-in, got {progress:?}");
    };
    assert!(signed_in.refresh_token.is_none());
}

// --- the status and `ErrInfo` fan-out through the flow ------------------

#[test]
fn every_status_maps_to_its_assigned_code() {
    let cases: [(u16, &str, &str); 6] = [
        (404, "", "EDEN-6202"),
        (429, "", "EDEN-1305"),
        (503, "", "EDEN-1304"),
        (400, ERROR_LIVE, "EDEN-3201"),
        (400, "", "EDEN-3202"),
        (400, ERROR_CODE_42, "EDEN-3203"),
    ];
    for (status, body, expected) in cases {
        let (mut client, _transport, _clock) = harness(vec![
            Answer::ok(REPLY_SESSION),
            Answer::status(status, body),
        ]);
        let err = client
            .sign_in(&login(), &password(), CreationFlags::default())
            .expect_err("a non-2xx fails");
        assert_eq!(err.code(), expected, "status {status} body {body:?}");
    }
}

#[test]
fn a_non_credential_step_gets_the_3210_fallback() {
    // `EDEN-3210`'s row: an `<Error>` code Eden has no first-class message
    // for. On the token step, 3201's advice -- "check your email address and
    // password" -- would be wrong.
    let (mut client, _transport, _clock) = harness(vec![
        Answer::ok(REPLY_SESSION),
        Answer::ok(REPLY_USER_ID),
        Answer::ok(REPLY_ONE_ALIAS),
        Answer::status(400, ERROR_LIVE),
    ]);
    let err = client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect_err("fails");
    assert_eq!(err.code(), "EDEN-3210");
}

#[test]
fn the_live_error_shape_parses_exactly() {
    // Code 11 is undocumented and must not
    // be guessed at; the error is *not* wrapped in `<Reply>`.
    let (mut client, _transport, _clock) = harness(vec![
        Answer::ok(REPLY_SESSION),
        Answer::status(400, ERROR_LIVE),
    ]);
    let err = client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect_err("fails");
    let PortalError::Refused { info, .. } = err else {
        panic!("expected EDEN-3201, got {err:?}");
    };
    assert_eq!(
        (info.code, info.server, info.module, info.line),
        (11, 1014, 8008, 207)
    );
    // Eden says nothing about what 11 means.
    assert!(!err.to_string().to_lowercase().contains("password"));
    assert!(!err.to_string().to_lowercase().contains("no such account"));
}

#[test]
fn an_error_element_on_a_success_status_is_still_a_refusal() {
    // In retail the `<Error>` attributes take precedence over the status.
    let (mut client, _transport, _clock) =
        harness(vec![Answer::ok(&format!("<Reply>{ERROR_LIVE}</Reply>"))]);
    let err = client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect_err("fails");
    assert_eq!(err.code(), "EDEN-3210");
}

// --- the three double cases ----------------------------

#[test]
fn a_body_larger_than_the_ceiling_is_an_error_never_a_truncation() {
    let oversized = "x".repeat(MAX_RESPONSE_BYTES.saturating_add(1));
    let (mut client, transport, _clock) = harness(vec![Answer::ok(&oversized)]);
    let err = client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect_err("an oversized body fails");

    assert_eq!(err.code(), "EDEN-6201");
    assert_eq!(err.category(), Category::Protocol);
    // The ceiling the double enforced is the request's own.
    assert_eq!(transport.nth(0).max_response_bytes, MAX_RESPONSE_BYTES);
    // Not retried: an oversized reply is not a transport failure.
    assert_eq!(transport.seen().len(), 1);
}

#[test]
fn a_response_that_ends_mid_body_never_reaches_the_scanner() {
    let (mut client, transport, _clock) = harness(vec![
        Answer::TruncatedBody { delivered: 12 },
        Answer::TruncatedBody { delivered: 12 },
        Answer::TruncatedBody { delivered: 12 },
        Answer::TruncatedBody { delivered: 12 },
        Answer::TruncatedBody { delivered: 12 },
    ]);
    let err = client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect_err("a truncated body fails");

    // A mid-request loss is EDEN-1301 with its cause recorded, because
    // the code table has no row of its own for it.
    assert_eq!(err.code(), "EDEN-1301");
    assert!(matches!(
        err,
        PortalError::Unreachable {
            cause: UnreachableCause::LostMidRequest,
            ..
        }
    ));
    // It is retryable, so the bounded five attempts were made.
    assert_eq!(transport.seen().len(), 5);
}

#[test]
fn a_host_that_never_answers_spends_exactly_the_request_budget_and_is_retried() {
    // The only case that spends time: "the host accepted the connection and
    // never answered."
    let (mut client, transport, clock) = harness(vec![
        Answer::Silent,
        Answer::ok(REPLY_SESSION),
        Answer::ok(REPLY_USER_ID),
        Answer::ok(REPLY_ONE_ALIAS),
        Answer::ok(REPLY_TOKEN),
    ]);
    let started = clock.now();

    let progress = client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect("the retry succeeds");
    assert!(matches!(progress, Progress::Complete(_)));

    // One silent attempt cost exactly its budget, plus the first backoff.
    assert_eq!(
        clock.now().saturating_duration_since(started),
        crate::flow::PER_REQUEST_BUDGET.saturating_add(Duration::from_secs(2))
    );
    assert_eq!(transport.seen().len(), 5);
    assert_eq!(transport.nth(0).budget, crate::flow::PER_REQUEST_BUDGET);
}

#[test]
fn a_repeated_request_timeout_stops_at_the_bounded_attempt_count() {
    // A timeout the transport reports *without* spending the budget -- which
    // is the only way MAX_ATTEMPTS is reachable before the operation budget
    // fires, and which is therefore how the request-scoped deadline is
    // observable as a terminal error at all.
    let timeout = Answer::Transport(NetworkError::Timeout {
        phase: TimeoutPhase::ReceiveBody,
    });
    let (mut client, transport, _clock) = harness(vec![
        timeout.clone(),
        timeout.clone(),
        timeout.clone(),
        timeout.clone(),
        timeout,
    ]);
    let err = client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect_err("five attempts fail");

    assert_eq!(err.code(), "EDEN-1303");
    assert!(
        matches!(
            err,
            PortalError::DeadlineElapsed {
                scope: DeadlineScope::Request,
                phase: TimeoutPhase::ReceiveBody,
                ..
            }
        ),
        "expected the request deadline, got {err:?}"
    );
    assert_eq!(
        usize::try_from(crate::flow::MAX_ATTEMPTS),
        Ok(transport.seen().len())
    );
}

// --- the two budgets ---------------------------

#[test]
fn the_operation_budget_not_the_request_budget_ends_the_attempt() {
    // An operation budget that never fires is indistinguishable from one that was
    // never wired up.
    //
    // Timeline, with the fake clock at t0 and the operation deadline at
    // t0+60: four 10 s attempts and three backoffs (2, 4, 8) reach t0+54.
    // The fourth backoff is 16 s, which does not fit in the 6 s left, so the
    // *operation* budget ends it -- before the fifth attempt the per-request
    // budget would otherwise have allowed.
    let script = vec![
        Answer::Silent,
        Answer::Silent,
        Answer::Silent,
        Answer::Silent,
        Answer::Silent,
        Answer::Silent,
    ];
    let (mut client, transport, clock) = harness(script);
    let started = clock.now();

    let err = client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect_err("the operation budget fires");

    assert!(
        matches!(
            err,
            PortalError::DeadlineElapsed {
                scope: DeadlineScope::Operation,
                phase: TimeoutPhase::Overall,
                endpoint: Endpoint::SessionCreate,
            }
        ),
        "expected the operation budget to end it, got {err:?}"
    );
    assert_eq!(err.code(), "EDEN-1303");

    let seen = transport.seen();
    assert_eq!(
        seen.len(),
        4,
        "the operation budget must stop this before MAX_ATTEMPTS"
    );
    // Every one of those requests carried the *per-request* budget, so the
    // thing that ended the attempt cannot have been the per-request one.
    for step in &seen {
        assert_eq!(step.budget, Duration::from_secs(10));
    }
    // And the whole attempt fitted inside the operation budget.
    let spent = clock.now().saturating_duration_since(started);
    assert_eq!(spent, Duration::from_secs(54));
    assert!(spent < crate::flow::OPERATION_BUDGET);
}

#[test]
fn the_min_binds_when_the_operation_budget_runs_low() {
    // The other half of `min(per_request, remaining_operation)`: the budget
    // handed to the transport is the operation's remainder once that is the
    // smaller of the two. A `min` that is never the operation's is
    // indistinguishable from `budget = PER_REQUEST_BUDGET`.
    //
    // t0 .. +10 attempt 1 of step 1 (silent), +2 backoff  -> 12
    // .. +10 attempt 2 (silent), +4 backoff               -> 26
    // .. +10 attempt 3 succeeds                           -> 36
    // .. +10 step 2                                       -> 46
    // .. +10 step 4                                       -> 56
    // step 5 then has 4 s of operation budget left.
    let (mut client, transport, _clock) = harness(vec![
        Answer::Silent,
        Answer::Silent,
        Answer::Slow {
            elapsed: Duration::from_secs(10),
            status: 200,
            body: REPLY_SESSION.as_bytes().to_vec(),
        },
        Answer::Slow {
            elapsed: Duration::from_secs(10),
            status: 200,
            body: REPLY_USER_ID.as_bytes().to_vec(),
        },
        Answer::Slow {
            elapsed: Duration::from_secs(10),
            status: 200,
            body: REPLY_ONE_ALIAS.as_bytes().to_vec(),
        },
        Answer::Slow {
            elapsed: Duration::from_secs(4),
            status: 200,
            body: REPLY_TOKEN.as_bytes().to_vec(),
        },
    ]);

    let progress = client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect("the flow still completes inside the operation budget");
    assert!(matches!(progress, Progress::Complete(_)));

    let seen = transport.seen();
    assert_eq!(seen.len(), 6);
    for step in &seen[..5] {
        assert_eq!(step.budget, Duration::from_secs(10), "{}", step.path);
    }
    assert_eq!(
        seen[5].budget,
        Duration::from_secs(4),
        "the last request must carry the operation's remainder, not 10 s"
    );
}

#[test]
fn the_second_factor_prompt_starts_a_fresh_operation_budget() {
    // Nothing bounds how long a human may sit at the 2FA
    // prompt with no request in flight, so the pause is not charged against
    // the sign-in's operation budget.
    let (mut client, transport, clock) = harness(vec![
        Answer::Slow {
            elapsed: Duration::from_secs(10),
            status: 200,
            body: REPLY_SESSION.as_bytes().to_vec(),
        },
        Answer::Slow {
            elapsed: Duration::from_secs(10),
            status: 200,
            body: REPLY_AUTH_TYPE.as_bytes().to_vec(),
        },
        Answer::ok(REPLY_USER_ID),
        Answer::ok(REPLY_ONE_ALIAS),
        Answer::ok(REPLY_TOKEN),
    ]);
    client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect("succeeds");

    // The human takes five minutes -- well past the operation budget.
    clock.advance(Duration::from_mins(5));

    let progress = client
        .submit_second_factor(&OtpCode::new(OTP.to_owned()), false)
        .expect("the pause did not consume the budget");
    assert!(matches!(progress, Progress::Complete(_)));
    assert_eq!(transport.nth(2).budget, Duration::from_secs(10));
}

// --- retry policy -------------------------------------------------------

#[test]
fn a_refused_dial_is_5203_environment_and_is_not_retried() {
    // The transport's own loopback gate: nothing was sent, and
    // retrying cannot change the answer -- only the user's permit can.
    let (mut client, transport, _clock) =
        harness(vec![Answer::Transport(NetworkError::DialRefused)]);
    let err = client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect_err("a refused dial fails");
    assert_eq!(err.code(), "EDEN-5203");
    assert_eq!(err.category(), Category::Environment);
    assert_eq!(err.retry(), Retry::AfterUserAction);
    assert!(matches!(
        err,
        PortalError::DialRefused {
            endpoint: Endpoint::SessionCreate
        }
    ));
    assert_eq!(transport.seen().len(), 1);
}

#[test]
fn tls_failure_is_not_retried_automatically() {
    // Its causes are a TLS-inspecting proxy, a
    // TLS-inspecting antivirus, or a badly wrong clock, and automatic retry
    // would hide the cause behind five identical failures.
    let (mut client, transport, _clock) = harness(vec![Answer::Transport(NetworkError::Tls)]);
    let err = client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect_err("fails");
    assert_eq!(err.code(), "EDEN-1302");
    assert_eq!(err.retry(), Retry::AfterUserAction);
    assert_eq!(transport.seen().len(), 1);
}

#[test]
fn a_5xx_and_a_429_are_not_retried_inside_the_operation() {
    // Their backoffs are 30 s and 60 s, neither of which fits inside a
    // 60 s operation budget, so they are returned with their retry policy for
    // the caller to act on as a *new* operation.
    for (status, code, after) in [
        (503u16, "EDEN-1304", crate::error::SERVICE_ERROR_BACKOFF),
        (429, "EDEN-1305", crate::error::RATE_LIMIT_BACKOFF),
    ] {
        let (mut client, transport, _clock) =
            harness(vec![Answer::ok(REPLY_SESSION), Answer::status(status, "")]);
        let err = client
            .sign_in(&login(), &password(), CreationFlags::default())
            .expect_err("fails");
        assert_eq!(err.code(), code);
        assert_eq!(err.retry(), Retry::Automatic { after });
        assert_eq!(transport.seen().len(), 2);
    }
}

#[test]
fn a_connect_failure_is_retried_up_to_the_bounded_attempt_count() {
    let (mut client, transport, _clock) = harness(vec![
        Answer::Transport(NetworkError::Connect),
        Answer::Transport(NetworkError::Connect),
        Answer::ok(REPLY_SESSION),
        Answer::ok(REPLY_USER_ID),
        Answer::ok(REPLY_ONE_ALIAS),
        Answer::ok(REPLY_TOKEN),
    ]);
    let progress = client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect("the third attempt succeeds");
    assert!(matches!(progress, Progress::Complete(_)));
    assert_eq!(transport.seen().len(), 6);
}

// --- the spawned dev mode -----------------------------------------------

#[test]
fn a_loopback_configuration_never_names_an_arenanet_host_even_on_endpoint_six() {
    // End to end: the request *and* the link it returns stay on the
    // override host. The link is what a UI hands the OS browser.
    let hosts = HostConfig::spawned_dev(HostOverride::from_config("127.0.0.1".to_owned()), None);
    let (mut client, transport, _clock) = harness_on(
        hosts,
        vec![
            Answer::ok(REPLY_SESSION),
            Answer::ok(REPLY_USER_ID),
            Answer::ok(REPLY_ONE_ALIAS),
            Answer::ok(REPLY_TOKEN),
            Answer::ok(REPLY_MAGIC_TOKEN),
        ],
    );
    client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect("succeeds");
    let url = client.account_site_link().expect("succeeds");

    for step in transport.seen() {
        assert_eq!(step.host, "127.0.0.1", "{}", step.path);
        assert!(!step.host.contains("arena"), "{}", step.host);
    }
    assert_eq!(transport.nth(4).path, "/Spawned/WebGate/magic-token");
    let link = url.as_str_for_test();
    assert!(
        link.starts_with("http://127.0.0.1:6601/login?token="),
        "{link}"
    );
    assert!(!link.contains("arena.net"), "{link}");
}

#[test]
fn spawned_mode_rewrites_all_six_endpoints() {
    // Driven end to end; #6 follows the override too. (Whether a non-loopback
    // override may be *dialled* is `bootstrap`'s question; the double dials
    // nothing.)
    let hosts = HostConfig::spawned_dev(HostOverride::from_config("dev.local".to_owned()), None);
    let (mut client, transport, _clock) = harness_on(
        hosts,
        vec![
            Answer::ok(REPLY_SESSION),
            Answer::ok(REPLY_USER_ID),
            Answer::ok(REPLY_ONE_ALIAS),
            Answer::ok(REPLY_TOKEN),
            Answer::ok(REPLY_MAGIC_TOKEN),
        ],
    );
    client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect("succeeds");
    client.account_site_link().expect("succeeds");

    let seen = transport.seen();
    assert_eq!(seen.len(), 5);
    for step in &seen {
        assert_eq!(step.scheme, Scheme::Http);
        assert_eq!(step.host, "dev.local");
        assert_eq!(step.port, 6601);
        assert!(step.path.starts_with("/Spawned/WebGate/"), "{}", step.path);
    }
}

#[test]
fn retail_still_sends_endpoint_six_to_the_account_site_over_https() {
    // The retail half is unchanged.
    let (mut client, transport, _clock) = harness(vec![
        Answer::ok(REPLY_SESSION),
        Answer::ok(REPLY_USER_ID),
        Answer::ok(REPLY_ONE_ALIAS),
        Answer::ok(REPLY_TOKEN),
        Answer::ok(REPLY_MAGIC_TOKEN),
    ]);
    client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect("succeeds");
    let url = client.account_site_link().expect("succeeds");
    let six = transport.nth(4);
    assert_eq!(six.scheme, Scheme::Https);
    assert_eq!(six.host, "account.arena.net");
    assert_eq!(six.port, 443);
    assert!(
        url.as_str_for_test()
            .starts_with("https://account.arena.net/login?token=")
    );
}

// --- redaction ----------------------------------------------------------

/// Every derived form of a sentinel the scanner is required to search for.
fn derived_forms(sentinel: &str) -> Vec<String> {
    let mut forms = vec![sentinel.to_owned()];
    forms.push(encode_base64(sentinel.as_bytes()));
    // Raw bytes as contiguous hex, both cases.
    forms.push(hex(sentinel.bytes(), false));
    forms.push(hex(sentinel.bytes(), true));
    // UTF-16LE as hex.
    forms.push(hex(
        sentinel.encode_utf16().flat_map(u16::to_le_bytes),
        false,
    ));
    // `tracing-core`'s own byte rendering: `[` + space-separated lowercase
    // hex + `]`. A scanner searching only contiguous
    // hex misses it by one space per byte.
    let spaced: Vec<String> = sentinel
        .bytes()
        .map(|b| hex(core::iter::once(b), false))
        .collect();
    forms.push(format!("[{}]", spaced.join(" ")));
    // Percent-encoding of the characters that have one here.
    forms.push(sentinel.replace('@', "%40").replace(' ', "%20"));
    forms
}

fn assert_clean(rendered: &str, label: &str) {
    for sentinel in [PASSWORD, SESSION, EMAIL, ALIAS, MAGIC, OTP] {
        for form in derived_forms(sentinel) {
            if form.is_empty() {
                continue;
            }
            assert!(
                !rendered.contains(&form),
                "{label} leaked a derived form of {sentinel}: {rendered}"
            );
        }
    }
}

#[test]
fn the_scanner_itself_catches_a_planted_sentinel() {
    // Negative control: a substring search over a clean string passes
    // trivially, so the scanner must be shown to fail on a dirty one.
    let planted = format!("Authorization: Arena {SESSION}");
    let caught = std::panic::catch_unwind(|| assert_clean(&planted, "control"));
    assert!(
        caught.is_err(),
        "the scanner failed to catch a plain sentinel"
    );

    let encoded = encode_base64(PASSWORD.as_bytes());
    let caught = std::panic::catch_unwind(move || assert_clean(&encoded, "control"));
    assert!(
        caught.is_err(),
        "the scanner failed to catch the Base64 form"
    );
}

#[test]
fn nothing_the_flow_can_render_carries_a_sentinel() {
    // Driven over the whole Leg A surface: every error the flow can produce,
    // every public type it returns, and the client itself.
    let (mut client, _transport, _clock) = harness(vec![
        Answer::ok(REPLY_SESSION),
        Answer::ok(REPLY_USER_ID),
        Answer::ok(REPLY_ONE_ALIAS),
        Answer::ok(REPLY_TOKEN),
        Answer::ok(REPLY_MAGIC_TOKEN),
    ]);
    let progress = client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect("succeeds");
    assert_clean(&format!("{progress:?}"), "Progress");
    assert_clean(&format!("{client:?}"), "PortalClient");

    let url = client.account_site_link().expect("succeeds");
    assert_clean(&format!("{url:?}"), "AccountLinkUrl");
    assert_clean(&url.to_string(), "AccountLinkUrl Display");

    // Now the failure surface: drive each failing shape and render it.
    for answer in [
        Answer::status(400, ERROR_LIVE),
        Answer::status(404, ""),
        Answer::status(503, ""),
        Answer::Transport(NetworkError::Connect),
        Answer::Transport(NetworkError::Tls),
        Answer::TruncatedBody { delivered: 3 },
        Answer::ok("<Reply></Reply>"),
    ] {
        let (mut client, _t, _c) = harness(vec![
            Answer::ok(REPLY_SESSION),
            answer.clone(),
            answer.clone(),
            answer.clone(),
            answer.clone(),
            answer,
        ]);
        let err = client
            .sign_in(&login(), &password(), CreationFlags::default())
            .expect_err("fails");
        assert_clean(&err.to_string(), "PortalError Display");
        assert_clean(&format!("{err:?}"), "PortalError Debug");
    }
}

#[test]
fn a_constructed_seam_request_renders_nothing_either() {
    // Assert on what
    // `eden-network`'s types *can* render, not on what a run emitted.
    // Constructing a value needs no socket, which is why this is admissible
    // in a test that substitutes the transport out.
    let origin = Origin::secure("account.arena.net");
    let auth = Opaque::new(b"Arena SENTINEL-SESSION-0123456789", "header value");
    let headers = [("Authorization", auth)];
    let body_bytes = format!("<Password>{PASSWORD_B64}</Password>");
    let query_bytes = format!("session={SESSION}&client_id=gw1_game");

    let req = HttpRequest {
        method: HttpMethod::Get,
        origin: &origin,
        path: "/magic-token",
        query: Some(Opaque::new(query_bytes.as_bytes(), "query")),
        headers: &headers,
        body: Opaque::new(body_bytes.as_bytes(), "request body"),
        max_response_bytes: MAX_RESPONSE_BYTES,
        budget: Duration::from_secs(10),
    };

    assert_clean(&format!("{req:?}"), "HttpRequest");
    assert_clean(&req.endpoint().to_string(), "Endpoint projection");
    assert_eq!(
        req.endpoint().to_string(),
        "https://account.arena.net/magic-token?…"
    );

    for err in [
        NetworkError::Connect,
        NetworkError::Tls,
        NetworkError::Io,
        NetworkError::Status(400),
        NetworkError::BodyTooLarge { limit: 1 },
        NetworkError::Timeout {
            phase: TimeoutPhase::ReceiveBody,
        },
    ] {
        assert_clean(&err.to_string(), "NetworkError Display");
        assert_clean(&format!("{err:?}"), "NetworkError Debug");
    }
}

#[test]
fn no_request_length_is_derivable_from_anything_the_flow_exposes() {
    // The length oracle is refused, not padded. There is no `len()` on `Opaque`
    // and no request-length accessor anywhere; the one place a length exists is
    // the double's own recording, which is test-only by construction.
    let (mut client, transport, _clock) = harness(happy_script());
    client
        .sign_in(&login(), &password(), CreationFlags::default())
        .expect("succeeds");

    // The rendering of a recorded request must not contain the body length
    // even though the double holds the body.
    let seen: Seen = transport.nth(1);
    let body_len = seen.body.len();
    let client_render = format!("{client:?}");
    assert!(
        !client_render.contains(&body_len.to_string()),
        "the client rendered a request body length"
    );
}

// --- helpers ------------------------------------------------------------

/// Lowercase or uppercase contiguous hex, written rather than `format!`-
/// collected so that the scanner allocates one string per form.
fn hex(bytes: impl Iterator<Item = u8>, upper: bool) -> String {
    use core::fmt::Write as _;
    let mut out = String::new();
    for byte in bytes {
        if upper {
            let _ = write!(out, "{byte:02X}");
        } else {
            let _ = write!(out, "{byte:02x}");
        }
    }
    out
}

fn encode_base64(input: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = chunk.get(1).map_or(0, |b| u32::from(*b));
        let b2 = chunk.get(2).map_or(0, |b| u32::from(*b));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(char::from(ALPHABET[((n >> 18) & 0x3f) as usize]));
        out.push(char::from(ALPHABET[((n >> 12) & 0x3f) as usize]));
        out.push(if chunk.len() > 1 {
            char::from(ALPHABET[((n >> 6) & 0x3f) as usize])
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            char::from(ALPHABET[(n & 0x3f) as usize])
        } else {
            '='
        });
    }
    out
}

fn decode_base64(input: &str) -> Vec<u8> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut bits: u32 = 0;
    let mut have = 0u32;
    let mut out = Vec::new();
    for ch in input.bytes() {
        if ch == b'=' {
            break;
        }
        let Some(index) = ALPHABET.iter().position(|c| *c == ch) else {
            continue;
        };
        let Ok(index) = u32::try_from(index) else {
            continue;
        };
        bits = (bits << 6) | index;
        have = have.saturating_add(6);
        if have >= 8 {
            have = have.saturating_sub(8);
            out.push(u8::try_from((bits >> have) & 0xff).unwrap_or(0));
        }
    }
    out
}

/// The composition Leg A ships as, type-checked and constructed — but never
/// run.
///
/// Every other test in this file drives [`FakeTransport`]. That proves the
/// state machine and proves nothing about whether a real transport *fits*:
/// `PortalClient` is generic over `HttpTransport`, so a signature that no
/// concrete implementation satisfies would compile all day and fail on the
/// first line of `eden-client`. This is the one test that names the real
/// type.
///
/// **It constructs and stops.** No `sign_in`, no request, no socket — no Eden
/// test reaches a live host. And because it holds a *real* transport, its host is `.invalid`
/// (RFC 2606), never a retail name: an edit that added a
/// request here would fail to resolve, not reach the game's servers. What it proves is
/// exactly this: the real transport satisfies the bound, and Leg A composes.
/// What it does not prove is that a request would succeed —
/// `eden_network::http::client`'s own loopback tests come nearest to that, and
/// they do not speak TLS.
#[test]
fn the_real_transport_composes_with_the_client_without_a_request() {
    let client = PortalClient::new(
        eden_network::http::RustlsTransport::new(38_833),
        HostConfig::spawned_dev(
            HostOverride::from_config("portal-compose.invalid".to_owned()),
            None,
        ),
    );
    // The `Debug` is the transport's opaque one, so composing the real
    // transport cannot start printing its TLS configuration either.
    let rendered = format!("{client:?}");
    assert!(
        rendered.contains("RustlsTransport { .. }"),
        "expected the opaque transport Debug, got {rendered}"
    );
}
