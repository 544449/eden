//! The **single** module in `eden-portal` that expands
//! [`redacted_newtype!`](eden_core::redacted_newtype), and therefore the only
//! place a Leg A credential can be read back out.
//!
//! Field list: the portal's sensitive fields.
//! Eden-original; the XML layouts are the client's.
//!
//! # Why the builders live here and not beside the endpoints
//!
//! `redacted_newtype!` generates no accessor and the inner field is private,
//! which in Rust means visible to the defining module and its children. So the
//! auditable escape set is not one identifier but "the inherent methods of
//! this module", and every one of them is named `*_on_wire`:
//!
//! ```text
//! rg -n 'fn \w+_on_wire' crates/eden-portal/src/creds.rs
//! rg -n 'redacted_newtype!' crates/eden-portal/src/     # exactly one file
//! ```
//!
//! The XML request builders are here for the same reason. The body builder
//! returns [`XmlBody`], never a `String` — `String` implements
//! `tracing::field::Value`, so `debug!(body = %body)` on a `format!`ed document
//! compiles with no sigil, no warning, and prints the password. Every per-field
//! newtype is bypassed by one `format!`, so the `format!` has to be inside the
//! module that owns the fields.
//!
//! The same argument applies one step earlier: the Base64 encoder is private to
//! this module and typed on both ends — `base64` takes a [`Password`] and
//! returns a [`Base64Password`]. The moment `fn base64(&str) -> String` exists,
//! the wrapper is gone one line after the encoder.
//!
//! # No `Secret<T>`
//!
//! Every field below is credential-bearing or identifying in *every* instance
//! of its type, which is exactly the dedicated-newtype criterion — the
//! mechanism with no unwrapped form, and therefore strictly stronger than a
//! wrapper. `Secret<T>` stays unbuilt.
//!
//! # The residue this does not close
//!
//! An accessor that returns `&str`, `String`, `&[u8]` or `Vec<u8>` reopens the
//! bare tracing route on its *return* value (`[u8]` implements `Value` and
//! renders as `[41 72 65 6e 61 …]`). Every read-out below therefore returns
//! [`Opaque`], which is **not** `Value` and has no `Display`, so the residue
//! for Leg A's three seam values is closed by typing rather than by review. The
//! two `[u8; 16]` readers are the exception and are marked as such.

use eden_core::{Opaque, redacted_newtype};
use eden_network::http::Origin;

// --- The Leg A type map --------------------------
//
// There is no `MagicTokenUrl`: see `MagicTokenQuery`.

// `Password` and `OtpCode` are declared in `eden-core` and re-exported here.
// They are the two credentials a *human types*, and
// `eden-cli` has no `eden-portal` edge — so declaring them there would leave no
// crate able to both read a terminal and construct the value. Everything below
// carries protocol and stays.
pub use eden_core::{OtpCode, Password};

redacted_newtype!(
    /// The Base64 password, as it appears in `<Password>`.
    ///
    /// **Reversible — treat as plaintext.** It reads like an opaque blob and
    /// would otherwise be logged by someone who thinks it is a hash.
    pub struct Base64Password(String) as "base64 password"
);

redacted_newtype!(
    /// The portal session id: `<Session>`,
    /// **and the whole `Authorization: Arena <session>` value**. A bearer
    /// credential.
    pub struct SessionId(String) as "session id"
);

redacted_newtype!(
    /// The assembled `Authorization` header value — `Arena 0` before a
    /// session exists, `Arena <session>` after.
    ///
    /// It is here for the same reason [`XmlBody`] is: the concatenation is what
    /// defeats field-level redaction, so the concatenation gets a type.
    pub struct AuthHeader(String) as "authorization header"
);

redacted_newtype!(
    /// The game token — `<Token>`, a `Guid`. The actual key to the game
    /// account, and `AUTH_CMSG` 56 field 3 on Leg B.
    pub struct GameToken([u8; 16]) as "game token"
);

redacted_newtype!(
    /// `<RefreshToken>`. Long-lived.
    pub struct RefreshToken(String) as "refresh token"
);

redacted_newtype!(
    /// The query string of endpoint #6, `session=…&client_id=gw1_game`.
    ///
    /// **This stands in for a URL type**: the assembled *target* must not exist as a value above
    /// the transport seam at all. What does exist is the query, which crosses the seam as
    /// [`Opaque`] and has no rendering. There is no type here for a URL, because there is no URL.
    pub struct MagicTokenQuery(String) as "magic-token query"
);

redacted_newtype!(
    /// The account-site link endpoint #6 *returns*:
    /// `https://…/login?token=…&client_id=gw1_game`. A bearer credential in a
    /// query string.
    ///
    /// It is handed to the OS browser opener and
    /// **never rendered**. There is no "copy link" affordance and no "if the
    /// browser didn't open, use this address" fallback — both are the obvious
    /// helpful thing to build and both paste a live credential into whatever
    /// the user pastes into.
    pub struct AccountLinkUrl(String) as "account link url"
);

redacted_newtype!(
    /// An assembled XML request body.
    ///
    /// One `format!` bypasses every per-field newtype.
    pub struct XmlBody(String) as "request body"
);

redacted_newtype!(
    /// A response body, as received.
    ///
    /// Never rendered, and the justification is exhaustive
    /// rather than cautious: responses #1 and #2 carry the session and the
    /// refresh token, #5 the game token, #4 the aliases, and #6 is a
    /// credential-bearing URL. **All six are credential-bearing**, so the
    /// right expression of the rule is that there is no `String` form to
    /// leak.
    pub struct ResponseBody(String) as "response body"
);

redacted_newtype!(
    /// The portal user `Guid` — `<UserId>`, `AUTH_CMSG` 56 field 2.
    ///
    /// An identifier rather than a secret, but still a redacted newtype,
    /// because the only admissible rendering is
    /// [`ident_hash`](eden_core::ident_hash) and a type with no unwrapped form
    /// is what guarantees no other rendering exists.
    pub struct UserId([u8; 16]) as "user id"
);

redacted_newtype!(
    /// The login name / email — `<LoginName>`.
    pub struct LoginName(String) as "login name"
);

redacted_newtype!(
    /// A game-account alias — `<Alias>` in a response, `<AccountAlias>` in a
    /// request.
    pub struct AccountAlias(String) as "account alias"
);

// --- Wire read-outs. Every one is named `*_on_wire`. --------

impl SessionId {
    /// The same session for a detached site-link client
    /// (`PortalClient::site_link_client`); no rendering either.
    pub(crate) fn duplicate(&self) -> Self {
        Self(self.0.clone())
    }

    /// Wraps this session in the `Arena <session>` header value.
    ///
    /// The scheme stays in `eden-portal`: `eden-network` may not be the one
    /// constructing, parsing or recognising it, and it is structurally forced
    /// anyway because `SessionId` lives here.
    pub(crate) fn authorization_on_wire(&self) -> AuthHeader {
        AuthHeader(format!("Arena {}", self.0))
    }

    /// Endpoint #6's query string.
    ///
    /// `…/magic-token?session=%s&client_id=gw1_game`, GET,
    /// **no `Authorization` header** — the one request in Leg A where the
    /// session travels in the URL.
    pub(crate) fn magic_token_query_on_wire(&self) -> MagicTokenQuery {
        MagicTokenQuery(format!(
            "session={}&client_id={}",
            self.0, MAGIC_TOKEN_CLIENT_ID
        ))
    }
}

/// The `client_id` endpoint #6 sends. A constant, not a credential.
pub(crate) const MAGIC_TOKEN_CLIENT_ID: &str = "gw1_game";

/// The `Authorization` value used before a session exists (
/// `"Arena 0"`). Not a credential — it is a literal — but
/// it is produced through the same type so that the header slot has one type.
pub(crate) fn anonymous_authorization() -> AuthHeader {
    AuthHeader("Arena 0".to_owned())
}

impl AuthHeader {
    /// The single wire escape for the header value.
    pub(crate) fn opaque_on_wire(&self) -> Opaque<'_> {
        Opaque::new(self.0.as_bytes(), "header value")
    }
}

impl XmlBody {
    /// The single wire escape for a request body.
    pub(crate) fn opaque_on_wire(&self) -> Opaque<'_> {
        Opaque::new(self.0.as_bytes(), "request body")
    }

    /// The exact bytes, for the body-layout assertions.
    ///
    /// Test-only, and deliberately: this is the accessor whose return value
    /// reopens the bare tracing route, so it does not exist in a build that
    /// could log it.
    #[cfg(test)]
    pub(crate) fn as_str_for_test(&self) -> &str {
        &self.0
    }
}

impl MagicTokenQuery {
    /// The single wire escape for endpoint #6's query.
    pub(crate) fn opaque_on_wire(&self) -> Opaque<'_> {
        Opaque::new(self.0.as_bytes(), "query")
    }
}

impl ResponseBody {
    /// Wraps a response body, rejecting one that is not UTF-8.
    ///
    /// The portal's replies are hand-formatted ASCII XML, so
    /// a non-UTF-8 body is not a reply Eden can scan. Returning `None` rather
    /// than lossily converting keeps "Eden did not understand the reply"
    /// (`EDEN-6201`) distinct from "Eden read something that was not there".
    pub(crate) fn from_bytes(bytes: Vec<u8>) -> Option<Self> {
        String::from_utf8(bytes).ok().map(Self)
    }
}

impl ResponseBody {
    /// The scanner's read-out — the **incoming** wire boundary.
    ///
    /// Named `*_on_wire` so that the grep stays total across both directions.
    /// The return is a `&str`, which **is** `tracing::field::Value`, so the
    /// audit for this one is grep-and-review. Every call must be at, or one
    /// call from, [`crate::xml`]; a call anywhere else is a review failure.
    pub(crate) fn as_str_on_wire(&self) -> &str {
        &self.0
    }

    /// The body's length in bytes.
    ///
    /// `resp.body.len` is the **one** length that is logged: it is a server
    /// response length, and its one identifying component — the alias count —
    /// is already on the allow-list. No *request* length exists anywhere in
    /// this crate, which is why [`XmlBody`] has no such method.
    pub(crate) fn len_for_log(&self) -> usize {
        self.0.len()
    }
}

impl UserId {
    /// The 16 raw bytes, for `AUTH_CMSG` 56 field 2 on Leg B and for
    /// [`ident_hash`](eden_core::ident_hash).
    ///
    /// Returns `&[u8]`, which **is** `tracing::field::Value` — so it is audited
    /// by grep rather than closed by typing. Hash it or hand it to the wire; do
    /// not log it.
    pub fn as_bytes_on_wire(&self) -> &[u8; 16] {
        &self.0
    }
}

impl GameToken {
    /// The 16 raw bytes, for `AUTH_CMSG` 56 field 3 on Leg B.
    ///
    /// The same caveat as [`UserId::as_bytes_on_wire`], and this one is the
    /// actual key to the game account.
    pub fn as_bytes_on_wire(&self) -> &[u8; 16] {
        &self.0
    }
}

// --- Base64 -------------------------------------------------

/// Standard RFC 4648 alphabet, `+`/`/`, `=`-padded.
///
/// `arithmetic_side_effects` is satisfied by wrapping operations rather than
/// by an allow: every input here is a 6-bit value by construction, so the
/// wrap can never be reached and the reader does not have to take that on
/// trust from a comment.
const fn sextet(value: u8) -> u8 {
    match value {
        0..=25 => b'A'.wrapping_add(value),
        26..=51 => b'a'.wrapping_add(value.wrapping_sub(26)),
        52..=61 => b'0'.wrapping_add(value.wrapping_sub(52)),
        62 => b'+',
        _ => b'/',
    }
}

/// Base64 of the UTF-8 password, typed on both ends.
///
/// The client converts the password from UTF-16 to UTF-8 and Base64-encodes it. **The
/// password is not hashed, salted or challenged; confidentiality rests entirely on TLS.**
///
/// Assumed: the **standard alphabet with `=` padding**. If a sign-in ever
/// rejects a password whose encoding ends in padding, this is the first thing
/// to check.
pub(crate) fn base64(password: &Password) -> Base64Password {
    // `Password` is declared in `eden-core` now, so its
    // field is not reachable from here -- which is the guarantee working, not
    // an obstacle. The wire escape hands over `Opaque`, and this is the one
    // call site permitted to open it: `base64` *is* the transport seam.
    let input = password.opaque_on_wire().as_bytes_on_wire();
    let mut out = String::with_capacity(input.len().div_ceil(3).saturating_mul(4));

    for chunk in input.chunks(3) {
        let b0 = chunk.first().copied().unwrap_or(0);
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);

        out.push(char::from(sextet(b0.wrapping_shr(2))));
        out.push(char::from(sextet(
            (b0 & 0x03).wrapping_shl(4) | b1.wrapping_shr(4),
        )));
        out.push(if chunk.len() > 1 {
            char::from(sextet((b1 & 0x0f).wrapping_shl(2) | b2.wrapping_shr(6)))
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            char::from(sextet(b2 & 0x3f))
        } else {
            '='
        });
    }

    Base64Password(out)
}

// --- Request bodies ----------------------------------------
//
// All five bodies the client sends, tab and newline included; the tests assert
// the exact bytes.
//
// **No XML escaping**, deliberately. The client escapes nothing. Escaping here would be
// a divergence on the one path where the server's parser is unknown. See `xml.rs` for
// the reading side's matching posture.

/// The `GameCode` constant, `"gw1"`. On the diagnostics allow-list.
pub(crate) const GAME_CODE: &str = "gw1";

/// The `<Provider>` value for an ordinary portal login: provider empty,
/// plain login name.
const PROVIDER_PORTAL: &str = "Portal";

/// Which accounts `/users/login.xml` may create on the caller's behalf.
///
/// An optional `<CreationFlags>` block, bit 1
/// `<NoPortalAccount/>`, bit 0 `<NoGameAccount/>`. Both false emits no block
/// at all, which is Leg A's path.
///
/// Assumed: the *indentation* of the two child elements (the two tabs below),
/// following the surrounding layout. The enclosing `\t<CreationFlags>\n …
/// \t</CreationFlags>\n` matches every other element at that depth.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct CreationFlags {
    /// Bit 1. Do not create a portal account for this login name.
    pub no_portal_account: bool,
    /// Bit 0. Do not create a game account for this login name.
    pub no_game_account: bool,
}

impl CreationFlags {
    /// Whether any block is emitted at all.
    const fn is_empty(self) -> bool {
        !self.no_portal_account && !self.no_game_account
    }
}

/// Endpoint #2 — `POST /users/login.xml`.
///
/// The provider block is
/// `\t<Provider>Portal</Provider>\n\t<Password>%s</Password>\n`. Assumed: the
/// enclosing skeleton's exact whitespace.
pub(crate) fn login_body(login: &LoginName, password: &Password, flags: CreationFlags) -> XmlBody {
    use core::fmt::Write as _;

    let encoded = base64(password);
    let mut body = String::with_capacity(256);
    body.push_str("<Request>\n");
    // `write!` into a `String` is infallible, so the `Result` is discarded
    // rather than propagated: a body builder that could fail would put a
    // failure path inside a credential-bearing construction for no reason.
    let _ = writeln!(body, "\t<GameCode>{GAME_CODE}</GameCode>");
    let _ = writeln!(body, "\t<LoginName>{}</LoginName>", login.0);
    let _ = writeln!(body, "\t<Provider>{PROVIDER_PORTAL}</Provider>");
    let _ = writeln!(body, "\t<Password>{}</Password>", encoded.0);
    if !flags.is_empty() {
        body.push_str("\t<CreationFlags>\n");
        if flags.no_portal_account {
            body.push_str("\t\t<NoPortalAccount/>\n");
        }
        if flags.no_game_account {
            body.push_str("\t\t<NoGameAccount/>\n");
        }
        body.push_str("\t</CreationFlags>\n");
    }
    body.push_str("</Request>\n");
    XmlBody(body)
}

/// Endpoint #3 — `POST /my_account/upgrade_login.xml`.
///
/// The body: `<Request>\n\t<Otp>%S</Otp>\n\t%s\n</Request>\n`, where `%s` is
/// `<AllowlistIp/>` or empty.
///
/// Note the `\t\n` that the empty case produces. That is what the format
/// string yields and Eden reproduces it rather than tidying it: a tidied body
/// would differ from the client's.
pub(crate) fn second_factor_body(otp: &OtpCode, allowlist_ip: bool) -> XmlBody {
    let allowlist = if allowlist_ip { "<AllowlistIp/>" } else { "" };
    // `OtpCode` moved to `eden-core`, so the field is no
    // longer reachable and the value arrives as `Opaque`. The bytes came from a
    // `String`, so they are UTF-8 by construction and this never substitutes a
    // replacement character -- `from_utf8_lossy` returns `Cow::Borrowed` on
    // every input this can receive. It is used in preference to
    // `as_str_on_wire`'s `Result` because there is no error to report, and in
    // preference to a new `-> &str` accessor because that would add another
    // bare-log route.
    let code = String::from_utf8_lossy(otp.opaque_on_wire().as_bytes_on_wire());
    XmlBody(format!(
        "<Request>\n\t<Otp>{code}</Otp>\n\t{allowlist}\n</Request>\n"
    ))
}

/// Endpoint #4 — `POST /my_account/game_accounts.xml`.
///
/// The body: `<Request>\n\t<GameCode>%S</GameCode>\n</Request>\n`.
pub(crate) fn account_list_body() -> XmlBody {
    XmlBody(format!(
        "<Request>\n\t<GameCode>{GAME_CODE}</GameCode>\n</Request>\n"
    ))
}

/// Endpoint #5 — `POST /my_account/token.xml`.
///
/// The body:
/// `<Request>\n\t<GameCode>%S</GameCode>\n\t<AccountAlias>%S</AccountAlias>\n</Request>\n`.
pub(crate) fn game_token_body(alias: &AccountAlias) -> XmlBody {
    XmlBody(format!(
        "<Request>\n\t<GameCode>{GAME_CODE}</GameCode>\n\t<AccountAlias>{}</AccountAlias>\n</Request>\n",
        alias.0
    ))
}

// --- Identifier hashing, and the one derived construction ---------------
//
// Every type above already has the macro's `const fn new(inner) -> Self`, so
// the scanner in `xml.rs` wraps a parsed `&str` with `SessionId::new(..)` and
// no second constructor is needed. What is needed here is anything that
// *combines* values, because that is where a `format!` would otherwise escape
// the type system.

impl AccountAlias {
    // There is deliberately no `ident_bytes` here. This crate only ever logs
    // the alias count, so the hashing accessor would be a capability with no
    // consumer. Add it when something needs it, not before; `LoginName` has one
    // because `sign_in` uses it.

    /// The alias text, for the account chooser and for handing back to
    /// [`crate::PortalClient::choose_account`].
    ///
    /// The alias strings appear only in the chooser control the user is about
    /// to act on, never in an error message, a details block, a log line, or a
    /// fixture. The return is a `&str`, which **is** `tracing::field::Value` —
    /// so it is audited by grep, and the grep is for this method's name.
    #[must_use]
    pub fn as_str_for_chooser(&self) -> &str {
        &self.0
    }
}

impl LoginName {
    /// The login name's text, for the login screen's account field alone
    /// (the client presets its account field from `-email`). The field shows
    /// what the user typed or remembered anyway; never a log line, an error
    /// message or a fixture. Audited by grep on this name.
    #[must_use]
    pub fn as_str_for_login_field(&self) -> &str {
        &self.0
    }

    /// The bytes to hash for `account.hash`.
    pub(crate) fn ident_bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }

    /// Whether a `<LoginName>` read off a request names this login.
    /// [`crate::mock`]'s server side; a comparison, never a read-out.
    pub(crate) fn matches_on_wire(&self, text: &str) -> bool {
        self.0 == text
    }
}

/// Whether a `<Password>` read off a request is this password's Base64.
///
/// [`crate::mock`]'s server side. It compares encodings rather than decoding
/// the wire value, so no Base64 *decoder* exists in this crate.
pub(crate) fn password_matches_on_wire(password: &Password, text: &str) -> bool {
    base64(password).0 == text
}

/// Whether an `<Otp>` read off a request is this code. [`crate::mock`]'s
/// server side.
pub(crate) fn otp_matches_on_wire(otp: &OtpCode, text: &str) -> bool {
    otp.opaque_on_wire().as_bytes_on_wire() == text.as_bytes()
}

impl AccountLinkUrl {
    /// The link text. Test-only, like [`XmlBody::as_str_for_test`].
    #[cfg(test)]
    pub(crate) fn as_str_for_test(&self) -> &str {
        &self.0
    }

    /// Builds the account-site link from endpoint #6's `token` element.
    ///
    /// The link is `https://%s/login?token=%.*s&client_id=gw1_game`. Assumed:
    /// the host is `account.arena.net`, the only host in play for this
    /// endpoint; Eden uses it in retail. Under a host override the origin is
    /// the override's (`HostConfig::account_link_origin`).
    pub(crate) fn from_token(origin: &Origin, token: &str) -> Self {
        Self(format!(
            "{origin}/login?token={token}&client_id={MAGIC_TOKEN_CLIENT_ID}"
        ))
    }

    /// Account Deletion's link: the client appends [`DELETE_ACCOUNT_REDIRECT`]
    /// to the same link.
    #[must_use]
    pub fn with_delete_redirect(self) -> Self {
        Self(format!("{}{DELETE_ACCOUNT_REDIRECT}", self.0))
    }

    /// The link text, for the OS browser opener only: never logged, shown or
    /// kept.
    #[must_use]
    pub fn as_str_for_opener(&self) -> &str {
        &self.0
    }
}

/// What Account Deletion appends to the account-site link.
pub const DELETE_ACCOUNT_REDIRECT: &str = "&redirect_uri=/settings#delete-account";

#[cfg(test)]
mod tests {
    use super::{
        AccountAlias, CreationFlags, LoginName, OtpCode, Password, SessionId, account_list_body,
        anonymous_authorization, base64, game_token_body, login_body, second_factor_body,
    };

    const PASSWORD_SENTINEL: &str = "Xyzzy-P4ssw0rd-SENTINEL";
    const SESSION_SENTINEL: &str = "SENTINEL-SESSION-0123456789";
    const EMAIL_SENTINEL: &str = "sentinel@example.invalid";

    fn b64(s: &str) -> String {
        // Reaches into the newtype the same way the encoder does -- this is a
        // child module of `creds`, which is exactly the visibility rule the
        // redaction relies on.
        base64(&Password::new(s.to_owned())).0
    }

    #[test]
    fn base64_matches_rfc_4648_including_padding() {
        // The classic vectors. If the live portal ever rejects a password,
        // the alphabet and padding are the assumed half of `base64`'s docs and
        // these are what would change.
        assert_eq!(b64(""), "");
        assert_eq!(b64("f"), "Zg==");
        assert_eq!(b64("fo"), "Zm8=");
        assert_eq!(b64("foo"), "Zm9v");
        assert_eq!(b64("foob"), "Zm9vYg==");
        assert_eq!(b64("fooba"), "Zm9vYmE=");
        assert_eq!(b64("foobar"), "Zm9vYmFy");
    }

    #[test]
    fn base64_round_trips_non_ascii_utf8() {
        // The password arrives as UTF-16 and is converted by
        // the client before encoding, so multi-byte input is the
        // normal case, not an edge one.
        assert_eq!(b64("pässwörd"), "cMOkc3N3w7ZyZA==");
    }

    #[test]
    fn the_login_body_is_the_exact_expected_bytes() {
        let body = login_body(
            &LoginName::new(EMAIL_SENTINEL.to_owned()),
            &Password::new(PASSWORD_SENTINEL.to_owned()),
            CreationFlags::default(),
        );
        let expected = format!(
            "<Request>\n\
             \t<GameCode>gw1</GameCode>\n\
             \t<LoginName>{EMAIL_SENTINEL}</LoginName>\n\
             \t<Provider>Portal</Provider>\n\
             \t<Password>{}</Password>\n\
             </Request>\n",
            b64(PASSWORD_SENTINEL)
        );
        assert_eq!(body.as_str_for_test(), expected);
        // And the password is really Base64, not hashed.
        assert!(
            body.as_str_for_test()
                .contains("WHl6enktUDRzc3cwcmQtU0VOVElORUw=")
        );
    }

    #[test]
    fn creation_flags_emit_their_block_and_nothing_when_clear() {
        let both = login_body(
            &LoginName::new("a".to_owned()),
            &Password::new("b".to_owned()),
            CreationFlags {
                no_portal_account: true,
                no_game_account: true,
            },
        );
        assert!(both.as_str_for_test().contains(
            "\t<CreationFlags>\n\t\t<NoPortalAccount/>\n\t\t<NoGameAccount/>\n\t</CreationFlags>\n"
        ));

        let neither = login_body(
            &LoginName::new("a".to_owned()),
            &Password::new("b".to_owned()),
            CreationFlags::default(),
        );
        assert!(!neither.as_str_for_test().contains("CreationFlags"));
    }

    #[test]
    fn the_second_factor_body_reproduces_the_format_strings_stray_tab() {
        let otp = OtpCode::new("424242".to_owned());
        assert_eq!(
            second_factor_body(&otp, false).as_str_for_test(),
            "<Request>\n\t<Otp>424242</Otp>\n\t\n</Request>\n"
        );
        assert_eq!(
            second_factor_body(&otp, true).as_str_for_test(),
            "<Request>\n\t<Otp>424242</Otp>\n\t<AllowlistIp/>\n</Request>\n"
        );
    }

    #[test]
    fn the_account_list_and_token_bodies_are_exact() {
        assert_eq!(
            account_list_body().as_str_for_test(),
            "<Request>\n\t<GameCode>gw1</GameCode>\n</Request>\n"
        );
        assert_eq!(
            game_token_body(&AccountAlias::new("SentinelAlias".to_owned())).as_str_for_test(),
            "<Request>\n\t<GameCode>gw1</GameCode>\n\t<AccountAlias>SentinelAlias</AccountAlias>\n</Request>\n"
        );
    }

    #[test]
    fn the_authorization_value_is_arena_zero_then_arena_session() {
        let anon = anonymous_authorization();
        assert_eq!(anon.opaque_on_wire().as_str_on_wire(), Ok("Arena 0"));

        let session = SessionId::new(SESSION_SENTINEL.to_owned());
        let header = session.authorization_on_wire();
        assert_eq!(
            header.opaque_on_wire().as_str_on_wire(),
            Ok("Arena SENTINEL-SESSION-0123456789")
        );
    }

    #[test]
    fn endpoint_sixes_query_carries_the_session_and_renders_nothing() {
        let session = SessionId::new(SESSION_SENTINEL.to_owned());
        let query = session.magic_token_query_on_wire();

        assert_eq!(
            query.opaque_on_wire().as_str_on_wire(),
            Ok("session=SENTINEL-SESSION-0123456789&client_id=gw1_game")
        );
        // The whole point: it has a wire form and no rendering.
        assert_eq!(format!("{query:?}"), "[redacted magic-token query]");
        assert_eq!(query.to_string(), "[redacted]");
    }

    #[test]
    fn no_credential_type_renders_its_payload() {
        // No rendering of this module's types carries its payload, the
        // password's Base64 form included.
        let rendered = [
            format!("{:?}", Password::new(PASSWORD_SENTINEL.to_owned())),
            format!("{:?}", base64(&Password::new(PASSWORD_SENTINEL.to_owned()))),
            format!("{:?}", SessionId::new(SESSION_SENTINEL.to_owned())),
            format!("{:?}", LoginName::new(EMAIL_SENTINEL.to_owned())),
            format!("{:?}", AccountAlias::new("SentinelAlias".to_owned())),
            format!("{:?}", OtpCode::new("424242".to_owned())),
            format!(
                "{:?}",
                login_body(
                    &LoginName::new(EMAIL_SENTINEL.to_owned()),
                    &Password::new(PASSWORD_SENTINEL.to_owned()),
                    CreationFlags::default(),
                )
            ),
        ];

        let derived = b64(PASSWORD_SENTINEL);
        for text in &rendered {
            assert!(!text.contains("SENTINEL"), "leaked in {text}");
            assert!(!text.contains("Xyzzy"), "leaked in {text}");
            assert!(!text.contains(&derived), "leaked the Base64 form in {text}");
            assert!(!text.contains("424242"), "leaked in {text}");
            assert!(text.starts_with("[redacted "));
        }
    }
}
