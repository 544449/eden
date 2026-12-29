//! Offline stand-ins for the three seams, for the tests and for the
//! `EDEN_FLOW=mock` demo. **None of them opens a socket**.
//!
//! - [`MockPortal`] accepts one password, optionally asks for one code, and
//!   optionally offers several game accounts.
//! - [`MockAuthServer`] is the server end of the auth link, byte for byte: it
//!   answers the connect with a key frame, keeps the RC4 pair in step with the
//!   session, and answers `CtoA 56 / 10 / 41 / 7` from a [`MockAuthScript`].
//! - [`MockGame`] answers a connect with a scripted `StoC 405` and then
//!   hands out scripted world messages, and optionally a `StoC 421`
//!   ([`MockRedirect`]) to the next instance; with
//!   [`MockGame::with_guild_hall`] it answers `CtoS 176` with one, with
//!   [`MockGame::with_travel`] `CtoS 177` with one, with
//!   [`MockGame::with_observe`] `CtoS 142` with one, and with
//!   [`MockGame::with_server_clock`] it ticks `30 Advance` as a server does.
//!
//! **The key exchange is a test group.** [`mock_flow`]'s configuration and the server
//! share one invented key blob and one fixed exponent, and the server keys its
//! RC4 pair from them exactly as the session tests' `Peer` does
//! (`SessionCiphers::new` clones one keyed context into both directions, so
//! the client's receive keystream is the server's send keystream). The real
//! group is build-coupled and may not be hard-coded;
//! a test group makes that impossible to do by accident.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use eden_account::crypto::{
    CLIENT_KEY_BLOB_LEN, DH_VALUE_LEN, DhParams, KeyExchange, PrivateExponent, SERVER_MASK_LEN,
    SessionCiphers,
};
use eden_account::msg::ctoa::opcode as op;
use eden_account::msg::{ComputerName, Guid, MachineId, UserName};
use eden_core::{OtpCode, Password};
use eden_portal::{
    AccountAlias, AuthType, Blocked, Endpoint, ErrInfo, GameToken, LoginName, PortalError,
    Progress, SignedIn, UserId,
};

use super::transport::{
    AuthTransport, GameIoError, GameRedirect, GameTransport, GameUpdate, LinkIoError, MapEntry,
    PartyCommand, PortalSignIn, Received,
};
use super::{Clock, Flow};
use crate::session::LinkConfig;
use crate::session::play::GameHandoff;
use crate::world::StallNotice;

mod wire;
mod world;

pub use wire::MockCharacter;
#[cfg(test)]
pub(in crate::session) use wire::wstr;
pub use world::{
    MOCK_HEROES, MOCK_PARTY, MOCK_PLAYER_AGENT, MOCK_PLAYER_ID, MOCK_PLAYER_MODEL_ID,
    MOCK_PLAYER_PROFESSIONS, mock_hero_kind, mock_hero_stands, mock_world, mock_world_kinds,
};

/// The build id the mock link announces (the client's).
pub const MOCK_BUILD_ID: u32 = 38_833;

/// The 20-byte masked key the mock server sends in its `0x16` frame.
const SERVER_MASK: [u8; SERVER_MASK_LEN] = [
    0x5a, 0x01, 0x7f, 0x22, 0x93, 0x0c, 0xde, 0x44, 0x11, 0x68, 0xa3, 0x30, 0x02, 0xf1, 0x9c, 0x57,
    0x88, 0x21, 0x6b, 0xbe,
];

/// The account GUID the mock's `AtoC 17` carries. Invented.
pub const MOCK_ACCOUNT_GUID: Guid = Guid::new([0x11; 16]);

/// Retail's first encrypted write, `{1, 2}`…
const PREAMBLE: [u16; 2] = [op::UNNAMED_1, op::UNNAMED_2];
/// …with `CtoA 22` for a non-English language.
const PREAMBLE_LANGUAGE: [u16; 3] = [op::UNNAMED_1, op::UNNAMED_2, op::SET_LANGUAGE];
/// The write `AtoC 1` draws, `{0, 35, 56}`.
const LOGIN: [u16; 3] = [op::PING, op::MOTD_CRC, op::ACCOUNT_LOGIN_PORTAL];

/// The `ETerritory` the mock's login `AtoC 17` carries.
const MOCK_TERRITORY: u32 = 2;
/// Access feature id 1, the extra character slots (`PregameCharacters::slot_capacity`).
const FEATURE_EXTRA_SLOTS: u32 = 1;
/// The map `CtoA 37`'s `AtoC 9` hands out: Warrior's Isle (4).
pub const MOCK_GUILD_HALL_MAP: u32 = 4;

/// The invented key blob: `{version 1, g 2, N = 2^512 − 1, B}`.
fn mock_key_blob() -> [u8; CLIENT_KEY_BLOB_LEN] {
    let mut blob = [0u8; CLIENT_KEY_BLOB_LEN];
    let (head, rest) = blob.split_at_mut(8);
    // `version = 1`, `g = 2`, little-endian.
    head.copy_from_slice(&[1, 0, 0, 0, 2, 0, 0, 0]);
    let (n, b) = rest.split_at_mut(DH_VALUE_LEN);
    n.fill(0xFF);
    for (i, byte) in b.iter_mut().enumerate() {
        *byte = u8::try_from(i % 251).unwrap_or(1) | 1;
    }
    blob
}

/// The fixed exponent both ends key from.
fn mock_exponent() -> PrivateExponent {
    let mut bytes = [0u8; DH_VALUE_LEN];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::try_from(i % 256)
            .unwrap_or(0)
            .wrapping_mul(7)
            .wrapping_add(3);
    }
    PrivateExponent::new(bytes)
}

/// The account link configuration that talks to [`MockAuthServer`]. Fresh
/// per call: each sign-in consumes one.
///
/// **Not public**: it carries Headquarter's `"Wyatt"` / `"Wyatt-PC"`, a fixed
/// machine id and a build id — the values likeliest
/// to be on a list — so no live composition may reach it. Outside
/// this module it exists only inside [`mock_flow`], whose type admits the
/// mock transports and nothing else.
#[must_use]
pub(in crate::session::flow) fn mock_link_config() -> LinkConfig {
    LinkConfig {
        build_id: MOCK_BUILD_ID,
        key_blob: mock_key_blob(),
        exponent: mock_exponent(),
        // Headquarter's placeholders; never the OS's values.
        user_name: UserName::new("Wyatt".to_owned()),
        computer_name: ComputerName::new("Wyatt-PC".to_owned()),
        machine_id: MachineId::new(Guid::new([0xCD; 16])),
        motd_crc: 0,
        language: 0,
        login_character: None,
    }
}

/// A flow over the three mocks, keyed with the mock link configuration. The
/// only public way to that configuration: the transport types are fixed to the
/// mocks, so it can never meet a real socket.
pub fn mock_flow<W: Clone + Send, C: Clock>(
    portal: MockPortal,
    auth: MockAuthServer,
    game: MockGame<W>,
    clock: C,
) -> Flow<MockPortal, MockAuthServer, MockGame<W>, C> {
    Flow::new(
        portal,
        auth,
        game,
        clock,
        Box::new(|| Ok(mock_link_config())),
    )
}

// --- Leg A ------------------------------------------------------------------

/// What [`MockPortal`] accepts. `Debug` is hand-written: the sentinel
/// password and code are never printed.
#[derive(Clone)]
pub struct MockPortalScript {
    /// The one password that signs in. Any login name does.
    pub password: String,
    /// The one-time code, when the account asks for one.
    pub otp: Option<String>,
    /// Game accounts on the login; more than one offers the chooser.
    pub game_accounts: u32,
}

impl std::fmt::Debug for MockPortalScript {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MockPortalScript")
            .field("otp", &self.otp.as_ref().map(|_| "[redacted]"))
            .field("game_accounts", &self.game_accounts)
            .finish_non_exhaustive()
    }
}

impl Default for MockPortalScript {
    /// Password `eden`, no second factor, one game account.
    fn default() -> Self {
        Self {
            password: "eden".to_owned(),
            otp: None,
            game_accounts: 1,
        }
    }
}

/// Leg A, offline.
#[derive(Debug)]
pub struct MockPortal {
    script: MockPortalScript,
    awaiting_code: bool,
    awaiting_choice: bool,
    /// Sign-ins seen, successful or not.
    pub attempts: u32,
    /// One-time codes submitted, accepted or not.
    pub codes_sent: u32,
    /// The last code's `allowlistIp`.
    pub allowlist_ip: Option<bool>,
    /// The last account chosen, by its index in
    /// [`PortalSignIn::account_choices`].
    pub chosen: Option<usize>,
    /// The next sign-in panics, once ([`Self::panicking`]).
    panics: bool,
    /// Each sign-in first waits for a word here ([`Self::waiting_for`]).
    gate: Option<std::sync::mpsc::Receiver<()>>,
}

impl MockPortal {
    /// A portal answering by `script`.
    #[must_use]
    pub const fn new(script: MockPortalScript) -> Self {
        Self {
            script,
            awaiting_code: false,
            awaiting_choice: false,
            attempts: 0,
            codes_sent: 0,
            allowlist_ip: None,
            chosen: None,
            panics: false,
            gate: None,
        }
    }

    /// This portal's first sign-in panics; later ones
    /// answer as usual (a test of the worker's panic path and recovery).
    #[must_use]
    pub const fn panicking(mut self) -> Self {
        self.panics = true;
        self
    }

    /// Each sign-in waits for a word on `gate` before it answers (a sign-in stuck on
    /// the network, for the worker's Cancel).
    #[must_use]
    pub fn waiting_for(mut self, gate: std::sync::mpsc::Receiver<()>) -> Self {
        self.gate = Some(gate);
        self
    }

    /// The `EDEN-3201` a wrong password draws: a 4xx with a parsed `<Error>`,
    /// code 11 (as `eden_portal`'s mock); the client shows no box for code 1.
    const fn refused() -> PortalError {
        PortalError::Refused {
            endpoint: Endpoint::UsersLogin,
            info: ErrInfo {
                code: 11,
                server: 0,
                module: 0,
                line: 0,
            },
        }
    }

    fn signed_in() -> SignedIn {
        SignedIn {
            user_id: UserId::new([0x11; 16]),
            game_token: GameToken::new([0x22; 16]),
            refresh_token: None,
            expires_in: None,
        }
    }

    fn after_login(&mut self) -> Progress {
        if self.script.game_accounts > 1 {
            self.awaiting_choice = true;
            return Progress::Blocked(Blocked::ChooseGameAccount {
                count: self.script.game_accounts,
            });
        }
        Progress::Complete(Self::signed_in())
    }
}

impl PortalSignIn for MockPortal {
    fn sign_in(
        &mut self,
        _login: &LoginName,
        password: &Password,
    ) -> Result<Progress, PortalError> {
        self.attempts = self.attempts.saturating_add(1);
        if let Some(gate) = &self.gate {
            let _ = gate.recv();
        }
        #[allow(
            clippy::panic,
            clippy::manual_assert,
            reason = "the test seam's whole point"
        )]
        if std::mem::take(&mut self.panics) {
            panic!("mock portal: a provider assert");
        }
        self.awaiting_code = false;
        self.awaiting_choice = false;
        if password.opaque_on_wire().as_bytes_on_wire() != self.script.password.as_bytes() {
            return Err(Self::refused());
        }
        if self.script.otp.is_some() {
            self.awaiting_code = true;
            return Ok(Progress::Blocked(Blocked::SupplySecondFactor {
                method: AuthType::Totp,
            }));
        }
        Ok(self.after_login())
    }

    fn submit_second_factor(
        &mut self,
        otp: &OtpCode,
        allowlist_ip: bool,
    ) -> Result<Progress, PortalError> {
        self.codes_sent = self.codes_sent.saturating_add(1);
        self.allowlist_ip = Some(allowlist_ip);
        let Some(expected) = self.script.otp.as_ref().filter(|_| self.awaiting_code) else {
            return Err(PortalError::OperationOutOfOrder {
                what: "a second factor was submitted when none was requested",
            });
        };
        if otp.opaque_on_wire().as_bytes_on_wire() != expected.as_bytes() {
            return Err(PortalError::SecondFactorRejected { info: None });
        }
        self.awaiting_code = false;
        Ok(self.after_login())
    }

    fn choose_account(&mut self, index: usize) -> Result<Progress, PortalError> {
        let count = usize::try_from(self.script.game_accounts).unwrap_or(0);
        if !self.awaiting_choice || index >= count {
            return Err(PortalError::OperationOutOfOrder {
                what: "an account was chosen when no choice was outstanding",
            });
        }
        self.awaiting_choice = false;
        self.chosen = Some(index);
        Ok(Progress::Complete(Self::signed_in()))
    }

    /// [`MockPortalScript::game_accounts`] invented aliases,
    /// `Eden Account n` counting down, so the arrival order is not the
    /// chooser's sorted one.
    fn account_choices(&self) -> Vec<AccountAlias> {
        if !self.awaiting_choice {
            return Vec::new();
        }
        (0..self.script.game_accounts)
            .rev()
            .map(|n| AccountAlias::new(format!("Eden Account {}", n.saturating_add(1))))
            .collect()
    }

    /// The mock has no account site: every request fails as a link with no
    /// reply does, so an offline run never opens a browser.
    fn site_link_job(&self) -> Option<super::transport::SiteLinkJob> {
        Some(Box::new(|| {
            Err(PortalError::AccountSiteLinkFailed { status: None })
        }))
    }
}

// --- Leg B ------------------------------------------------------------------

/// What [`MockAuthServer`] answers.
#[derive(Clone, Debug, Default)]
pub struct MockAuthScript {
    /// The account's characters, in arrival order.
    pub roster: Vec<MockCharacter>,
    /// `Some`: the login's `AtoC 3` carries this net error.
    pub login_error: Option<u32>,
    /// The server closes the link right after the login reply.
    pub close_after_login: bool,
    /// The net error every delete draws (`0` deletes).
    pub delete_error: u32,
    /// The net error every written summary draws (`0` takes it).
    pub summary_error: u32,
    /// `Some`: the select's `AtoC 3` carries this net error.
    pub select_error: Option<u32>,
    /// `Some`: a Play's `CtoA 41` draws only an `AtoC 3` with this
    /// net error (no `AtoC 9`).
    pub instance_error: Option<u32>,
    /// `Some`: the login sends this blob as `AtoC 22`, and an upload
    /// (`CtoA 33` + `CtoA 32`) replaces it, so the next login hands it back.
    /// Invented ([`crate::options::save::AccountBlob::invented`]).
    pub account_prefs: Option<Vec<u8>>,
    /// The account's current character: the login's `AtoC 17 +0x30` is this
    /// roster slot's `Guid` (0 by default).
    pub current: usize,
    /// `Some`: a key check (`CtoA 28`) draws `AtoC 3` with this net error;
    /// `None`: `AtoC 21`, a known key.
    pub key_check_error: Option<u32>,
    /// The net errors the next add keys (`CtoA 30`) draw, in order; when it
    /// is empty an add succeeds (`AtoC 6`).
    pub add_key_errors: VecDeque<u32>,
}

/// Where the mock server's end of the link is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Link {
    Down,
    /// Connected; the 16-byte header is next.
    AwaitHeader,
    /// The client's public frame is next.
    AwaitPublic,
    Keyed,
    Closed,
}

/// The server end of the auth link, offline.
pub struct MockAuthServer {
    script: MockAuthScript,
    link: Link,
    ciphers: Option<SessionCiphers>,
    /// Ciphertext waiting for the client's next receive.
    outbox: VecDeque<Vec<u8>>,
    /// `CtoA` opcodes seen, in order (after the handshake).
    pub seen: Vec<u16>,
    /// The same, one entry per write: retail's flush grouping.
    pub flushes: Vec<Vec<u16>>,
    /// Every breach of retail's order: `{1, 2}` first, `56` only as
    /// `{0, 35, 56}` after `AtoC 1`, `41` and `13` right after `14`.
    pub violations: Vec<&'static str>,
    /// `(opcode, transaction id)` of every transaction the client opened,
    /// across connections (the counter's arithmetic is observable).
    pub transactions: Vec<(u16, u32)>,
    /// `AtoC 1` has gone out on this connection.
    registered: bool,
    /// An `AtoC 9` has gone out on this connection: a game is joined, and a
    /// lone `{41}` is an in-game redirect.
    in_game: bool,
    /// Connects seen.
    pub connects: u32,
    /// Every `CtoA 37`'s four words and `Guid`, in order.
    pub guild_hall_requests: Vec<([u32; 4], Guid)>,
    /// Every account prefs upload completed, in order (each answered by
    /// `AtoC 3 {trans, 0}`).
    pub prefs_uploads: Vec<Vec<u8>>,
    /// Every summary written (`CtoA 9`), in order.
    pub summaries: Vec<Vec<u8>>,
    /// Each `CtoA 30`'s `force` word, in order (the key is never kept).
    pub add_key_forces: Vec<u32>,
    /// How many `CtoA 28` came (the key is never kept).
    pub key_checks: u32,
    /// The upload being received: its transaction, total and bytes so far.
    prefs_upload: Option<(u32, usize, Vec<u8>)>,
    /// The link is dead without a close ([`Self::go_silent`]).
    silent: bool,
    /// The read error that ended the link ([`Self::break_with`]).
    read_error: Option<std::io::ErrorKind>,
}

impl std::fmt::Debug for MockAuthServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MockAuthServer")
            .field("link", &self.link)
            .field("flushes", &self.flushes)
            .field("violations", &self.violations)
            .finish_non_exhaustive()
    }
}

impl MockAuthServer {
    /// Refuses every later instance request with `error`.
    pub const fn refuse_instances(&mut self, error: u32) {
        self.script.instance_error = Some(error);
    }

    /// The server closes the link now.
    pub fn cut(&mut self) {
        self.outbox.clear();
        self.link = Link::Closed;
    }

    /// The link ends now with a failed read of this kind, not a close.
    pub fn break_with(&mut self, error: std::io::ErrorKind) {
        self.cut();
        self.read_error = Some(error);
    }

    /// The server sends an `AtoC 3` nobody asked for.
    pub fn send_error(&mut self, trans: u32, error: u32) {
        self.reply(wire::error_response(trans, error));
    }

    /// The link dies with no close and no reset, as when the network under
    /// it changes: writes are taken, nothing ever answers, until the next
    /// connect.
    pub fn go_silent(&mut self) {
        self.outbox.clear();
        self.silent = true;
    }

    /// A server answering by `script`.
    #[must_use]
    pub const fn new(script: MockAuthScript) -> Self {
        Self {
            script,
            link: Link::Down,
            ciphers: None,
            outbox: VecDeque::new(),
            seen: Vec::new(),
            flushes: Vec::new(),
            violations: Vec::new(),
            transactions: Vec::new(),
            registered: false,
            in_game: false,
            connects: 0,
            guild_hall_requests: Vec::new(),
            prefs_uploads: Vec::new(),
            prefs_upload: None,
            silent: false,
            read_error: None,
            summaries: Vec::new(),
            add_key_forces: Vec::new(),
            key_checks: 0,
        }
    }

    /// The GUID the mock gives roster slot `index`. Invented.
    #[must_use]
    pub fn character_guid(index: usize) -> Guid {
        Guid::new([0x40_u8.wrapping_add(u8::try_from(index % 64).unwrap_or(0)); 16])
    }

    fn reply(&mut self, mut plain: Vec<u8>) {
        if self.silent {
            return;
        }
        if let Some(ciphers) = self.ciphers.as_mut() {
            ciphers.encrypt_outbound(&mut plain);
        }
        self.outbox.push_back(plain);
    }

    fn key(&mut self) {
        let Ok(params) = DhParams::from_client_key_blob(&mock_key_blob()) else {
            self.link = Link::Closed;
            return;
        };
        let exchange = KeyExchange::start(&params, &mock_exponent());
        let mut frame = vec![0x00, 0x16];
        frame.extend_from_slice(&SERVER_MASK);
        self.outbox.push_back(frame);
        self.ciphers = Some(exchange.accept_server_mask(&SERVER_MASK));
        self.link = Link::Keyed;
    }

    fn answer(&mut self, send: wire::ClientSend) {
        match send {
            wire::ClientSend::Login { trans } => self.answer_login(trans),
            wire::ClientSend::Select { trans, name } => {
                let index = self
                    .script
                    .roster
                    .iter()
                    .position(|c| c.name.encode_utf16().eq(name.iter().copied()))
                    .unwrap_or(0);
                // The re-select `AtoC 17`: reduced, the selected character's GUID.
                self.reply(wire::account_info(
                    trans,
                    MOCK_ACCOUNT_GUID,
                    Self::character_guid(index),
                    0,
                    &[],
                ));
                let error = self.script.select_error.unwrap_or(0);
                self.reply(wire::error_response(trans, error));
            }
            wire::ClientSend::Delete { trans } => {
                let error = self.script.delete_error;
                self.reply(wire::error_response(trans, error));
            }
            wire::ClientSend::SetSummary { trans, summary } => {
                self.summaries.push(summary);
                let error = self.script.summary_error;
                self.reply(wire::error_response(trans, error));
            }
            wire::ClientSend::RequestInstance { trans, map_id } => {
                if let Some(error) = self.script.instance_error {
                    self.reply(wire::error_response(trans, error));
                } else {
                    self.in_game = true;
                    self.reply(wire::redirect(trans, map_id));
                }
            }
            // `AtoC 9` to the guild's hall.
            wire::ClientSend::RequestGuildHall {
                trans,
                words,
                guild,
            } => {
                self.guild_hall_requests.push((words, guild));
                if let Some(error) = self.script.instance_error {
                    self.reply(wire::error_response(trans, error));
                } else {
                    self.in_game = true;
                    self.reply(wire::redirect(trans, MOCK_GUILD_HALL_MAP));
                }
            }
            wire::ClientSend::Promotion { trans } => {
                self.reply(wire::promotion_bits(trans));
                self.reply(wire::error_response(trans, 0));
            }
            wire::ClientSend::KeyCheck { trans } => {
                self.key_checks = self.key_checks.saturating_add(1);
                match self.script.key_check_error {
                    Some(error) => self.reply(wire::error_response(trans, error)),
                    None => self.reply(wire::access_key_type(trans, MOCK_TERRITORY)),
                }
            }
            wire::ClientSend::AddKey { trans, force } => {
                self.add_key_forces.push(force);
                match self.script.add_key_errors.pop_front() {
                    Some(error) => self.reply(wire::error_response(trans, error)),
                    None => self.reply(wire::add_key_result(trans)),
                }
            }
            wire::ClientSend::Goodbye => self.link = Link::Closed,
            wire::ClientSend::PrefsBegin { trans, total } => {
                let total = usize::try_from(total).unwrap_or(usize::MAX);
                self.prefs_upload = Some((trans, total, Vec::new()));
            }
            wire::ClientSend::PrefsChunk { trans, chunk } => self.prefs_chunk(trans, &chunk),
            wire::ClientSend::Other => {}
        }
    }

    /// A `CtoA 32`: appended to its upload; the last one is answered with
    /// `AtoC 3 {trans, 0}` and the blob becomes the account's.
    fn prefs_chunk(&mut self, trans: u32, chunk: &[u8]) {
        let Some((open, total, bytes)) = self.prefs_upload.as_mut() else {
            self.violations.push("CtoA 32 with no CtoA 33");
            return;
        };
        if *open != trans {
            self.violations.push("CtoA 32 on another transaction");
            return;
        }
        bytes.extend_from_slice(chunk);
        if bytes.len() < *total {
            return;
        }
        if bytes.len() > *total {
            self.violations.push("CtoA 32 past its CtoA 33's total");
        }
        let Some((trans, _, blob)) = self.prefs_upload.take() else {
            return;
        };
        self.reply(wire::error_response(trans, 0));
        self.script.account_prefs = Some(blob.clone());
        self.prefs_uploads.push(blob);
    }

    /// Retail's order: `{1, 2}`
    /// alone in the first write, answered by `AtoC 1`; `56` only after it and
    /// only as `{0, 35, 56}`; `41` right after `14` in its write — except
    /// `{41}` alone once a game is joined, the in-game redirect (one
    /// transaction); `13` right after `14`. A breach is recorded, not refused:
    /// a test reads [`Self::violations`].
    fn check_order(&mut self, write: &[u16]) {
        if !self.registered {
            if write == PREAMBLE || write == PREAMBLE_LANGUAGE {
                self.registered = true;
                self.reply(wire::register(MOCK_TERRITORY));
            } else {
                self.violations.push("the first write is not {1, 2[, 22]}");
            }
            return;
        }
        if write.contains(&op::ACCOUNT_LOGIN_PORTAL) && write != LOGIN {
            self.violations.push("56 not sent as {0, 35, 56}");
        }
        if self.in_game && write == [op::REQUEST_GAME_INSTANCE] {
            return;
        }
        for (i, opcode) in write.iter().enumerate() {
            let before = i.checked_sub(1).and_then(|j| write.get(j));
            if matches!(*opcode, op::REQUEST_GAME_INSTANCE | op::DISCONNECT)
                && before != Some(&op::SET_PLAYER_STATUS)
            {
                self.violations
                    .push("41 or 13 not right after 14 in one write");
            }
        }
    }

    fn answer_login(&mut self, trans: u32) {
        if let Some(error) = self.script.login_error {
            self.reply(wire::error_response(trans, error));
            return;
        }
        let roster = self.script.roster.clone();
        for (index, character) in roster.iter().enumerate() {
            self.reply(wire::character(
                trans,
                Self::character_guid(index),
                character,
            ));
        }
        self.reply(wire::account_info(
            trans,
            MOCK_ACCOUNT_GUID,
            Self::character_guid(self.script.current),
            MOCK_TERRITORY,
            // Feature 1 (`{u16 id, u16 count}`) gives the roster two free
            // slots, as `PregameModel::demo`'s capacity; 2 and 3 as before.
            &[
                FEATURE_EXTRA_SLOTS | (u32::try_from(roster.len()).unwrap_or(0).min(0xffff) << 16),
                2,
                3,
            ],
        ));
        if let Some(blob) = self.script.account_prefs.clone() {
            self.reply(wire::account_auth_data(trans, &blob));
        }
        self.reply(wire::error_response(trans, 0));
        if self.script.close_after_login {
            self.link = Link::Closed;
        }
    }
}

impl AuthTransport for MockAuthServer {
    fn connect(&mut self) -> Result<(), LinkIoError> {
        self.connects = self.connects.saturating_add(1);
        self.ciphers = None;
        self.outbox.clear();
        self.registered = false;
        self.in_game = false;
        self.silent = false;
        self.read_error = None;
        self.link = Link::AwaitHeader;
        Ok(())
    }

    fn send(&mut self, bytes: &[u8]) -> Result<(), LinkIoError> {
        match self.link {
            Link::Down => Err(LinkIoError::Send),
            // Closed by the server: a write still lands in the socket buffer
            // until the client reads the close, as TCP does.
            Link::Closed => Ok(()),
            Link::AwaitHeader => {
                self.link = Link::AwaitPublic;
                Ok(())
            }
            Link::AwaitPublic => {
                self.key();
                Ok(())
            }
            Link::Keyed => {
                let mut plain = bytes.to_vec();
                if let Some(ciphers) = self.ciphers.as_mut() {
                    ciphers.decrypt_inbound(&mut plain);
                }
                let Some(sends) = wire::client_sends(&plain) else {
                    self.violations
                        .push("a write that does not split into CtoA messages");
                    return Ok(());
                };
                let opcodes: Vec<u16> = sends.iter().map(|(opcode, _)| *opcode).collect();
                self.check_order(&opcodes);
                self.seen.extend(&opcodes);
                self.flushes.push(opcodes);
                for (opcode, send) in sends {
                    if let Some(trans) = send.trans() {
                        self.transactions.push((opcode, trans));
                    }
                    self.answer(send);
                }
                Ok(())
            }
        }
    }

    fn disable_nagling(&mut self) {}

    /// Everything queued, in one run, as a socket read coalesces: the
    /// session takes any split (`session.rs` property 2), including the key
    /// frame and the first ciphertext together.
    fn receive(&mut self, _wait: Duration) -> Result<Received, LinkIoError> {
        if !self.outbox.is_empty() {
            let bytes: Vec<u8> = self.outbox.drain(..).flatten().collect();
            return Ok(Received::Bytes(bytes));
        }
        Ok(match self.link {
            Link::Closed => Received::Closed(self.read_error),
            _ => Received::Nothing,
        })
    }

    fn disconnect(&mut self) {
        self.link = Link::Down;
        self.ciphers = None;
        self.outbox.clear();
    }

    /// The new character joins the script's roster (a later select finds its
    /// `Guid` slot, a later login lists it); its record's summary goes back.
    fn create_offline(&mut self, name: &str, card: &crate::CharacterCard) -> Option<Vec<u8>> {
        let character = MockCharacter::from_card(name, card);
        let summary = character.summary();
        self.script.roster.push(character);
        Some(summary)
    }

    /// The mock creates with no wire message: the flow's Create is
    /// `create_offline` and no creation instance is asked for.
    fn creates_offline(&self) -> bool {
        true
    }
}

// --- Leg C ------------------------------------------------------------------

/// What [`MockGame`] answers.
#[derive(Clone, Debug)]
pub struct MockGameScript<W> {
    /// The `StoC 405` a connect draws.
    pub map: MapEntry,
    /// World messages handed out after the map, in order.
    pub world: Vec<W>,
    /// The server closes the link after the world messages.
    pub close_after_world: bool,
    /// The connect fails.
    pub refuse_connect: bool,
    /// The server never closes after `CtoS 8` (the leave runs out its wait).
    pub ignore_leave: bool,
    /// The first instance hands the player on after its world messages
    /// (`StoC 421`); every later connect loads the redirect's map.
    pub redirect: Option<MockRedirect>,
    /// The first instance answers its load with `StoC 401
    /// ErrorRedirect {mission}` and nothing else (no `405`); later connects
    /// load as usual.
    pub error_redirect: Option<u32>,
}

/// A scripted `StoC 421`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MockRedirect {
    /// The next instance.
    pub to: GameRedirect,
    /// The next instance's `StoC 405`.
    pub map: MapEntry,
}

/// A chat line [`MockGame`] took: no text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChatSent {
    /// The agent id field.
    pub agent: u32,
    /// The text's length, units.
    pub units: usize,
}

/// The shortest `30 Advance` the server clock sends, ms.
const SERVER_TICK_MS: u64 = 20;

/// The largest `30 Advance` delta: the client requires a non-negative signed time.
const MAX_ADVANCE_MS: u32 = i32::MAX.unsigned_abs();

/// [`MockGame::with_server_clock`]'s instance clock.
#[derive(Debug)]
struct ServerClock<W> {
    clock: Box<dyn Clock>,
    /// `30 Advance { delta_ms }` as a world message.
    advance: fn(u32) -> W,
    /// Where the instance clock stands (its last tick); `None` outside an
    /// instance.
    at: Option<Instant>,
}

impl<W> ServerClock<W> {
    /// The tick due now, if [`SERVER_TICK_MS`] have passed since the last:
    /// the whole milliseconds since, so the deltas sum to the wall time.
    fn tick(&mut self) -> Option<W> {
        let at = self.at?;
        let ms = self.clock.now().saturating_duration_since(at).as_millis();
        if ms < u128::from(SERVER_TICK_MS) {
            return None;
        }
        let delta = u32::try_from(ms).unwrap_or(u32::MAX).min(MAX_ADVANCE_MS);
        self.at = at.checked_add(Duration::from_millis(u64::from(delta)));
        Some((self.advance)(delta))
    }
}

/// The game link, offline.
#[derive(Debug)]
pub struct MockGame<W> {
    script: MockGameScript<W>,
    pending: VecDeque<GameUpdate<W>>,
    /// The last handoff's map id (the only field that is not a credential).
    pub joined_map_id: Option<u32>,
    /// Every stall notice sent, in order.
    pub stall_notices: Vec<StallNotice>,
    /// Every chat line sent, in order: its agent and length only.
    pub chat_sends: Vec<ChatSent>,
    /// Every party command sent, in order.
    pub party_commands: Vec<PartyCommand>,
    /// Every skillbar command sent, in order.
    pub skill_commands: Vec<crate::skillbar::SkillbarCommand>,
    /// Every language handed over, in order
    /// ([`GameTransport::set_language`]).
    pub languages: Vec<Option<u8>>,
    /// Connects seen.
    pub connects: u32,
    /// Closes seen.
    pub disconnects: u32,
    /// `CtoS 8`s seen.
    pub leaves: u32,
    /// `Some`: every connect hands this blob out as `StoC 181` after the map,
    /// and a `CtoS 0x45` replaces it ([`Self::with_char_prefs`]). Invented.
    char_prefs: Option<Vec<u8>>,
    /// Every `CtoS 0x45` blob sent, in order.
    pub char_prefs_sent: Vec<Vec<u8>>,
    /// Where a `CtoS 176 TravelGuildHall` sends the player
    /// ([`Self::with_guild_hall`]); `None` refuses the order.
    guild_hall: Option<MockRedirect>,
    /// Where a `CtoS 177 TravelMission` sends the player, its `map_id` the
    /// order's mission ([`Self::with_travel`]); `None` refuses the order.
    travel: Option<MockRedirect>,
    /// Where a `CtoS 142 ObserveGame` sends the player
    /// ([`Self::with_observe`]); `None` refuses the order.
    observe: Option<MockRedirect>,
    /// The map the next connect loads after a `176`, `177` or `142` answer.
    travelled: Option<MapEntry>,
    /// `Some`: the instance clock ticks ([`Self::with_server_clock`]).
    server_clock: Option<ServerClock<W>>,
    /// The link broke ([`Self::break_link`]): every poll and chat send fails.
    broken: bool,
}

impl<W: Clone> MockGame<W> {
    /// A game link answering by `script`.
    #[must_use]
    pub const fn new(script: MockGameScript<W>) -> Self {
        Self {
            script,
            pending: VecDeque::new(),
            joined_map_id: None,
            stall_notices: Vec::new(),
            chat_sends: Vec::new(),
            party_commands: Vec::new(),
            skill_commands: Vec::new(),
            languages: Vec::new(),
            connects: 0,
            disconnects: 0,
            leaves: 0,
            char_prefs: None,
            char_prefs_sent: Vec::new(),
            guild_hall: None,
            travel: None,
            observe: None,
            travelled: None,
            server_clock: None,
            broken: false,
        }
    }

    /// This mock ticking the instance clock as a game server does: once an
    /// instance's world messages are out, `30 Advance` (`advance` makes it)
    /// at least `SERVER_TICK_MS` apart by `clock`, until the link leaves
    /// or closes. Without it the drawn world's frame clock ramps to a stop
    /// 3.25 s after `31 Connect` (`crate::world::tracker`) and nothing moves,
    /// the player's own predicted walk included.
    #[must_use]
    pub fn with_server_clock(mut self, clock: impl Clock + 'static, advance: fn(u32) -> W) -> Self {
        self.server_clock = Some(ServerClock {
            clock: Box::new(clock),
            advance,
            at: None,
        });
        self
    }

    /// Starts (`true`) or stops the instance clock.
    fn run_clock(&mut self, on: bool) {
        if let Some(server) = self.server_clock.as_mut() {
            server.at = on.then(|| server.clock.now());
        }
    }

    /// The character's prefs blob the server holds (`StoC 181` on each
    /// connect; `crate::options::save::PrefBlob::invented_char`).
    #[must_use]
    pub fn with_char_prefs(mut self, blob: Vec<u8>) -> Self {
        self.char_prefs = Some(blob);
        self
    }

    /// This mock answering `CtoS 176 TravelGuildHall` as a server does (`473` →
    /// `421` → load): with a `421` to `hall`, whose map the next connect loads.
    /// `473 RedirectState` is not sent (nothing in Eden reads it).
    #[must_use]
    pub const fn with_guild_hall(mut self, hall: MockRedirect) -> Self {
        self.guild_hall = Some(hall);
        self
    }

    /// This mock answering `CtoS 177 TravelMission` as `176`: a `421` shaped
    /// as `to`, its `map_id` the order's `EMission`, whose `map` the next
    /// connect loads. `473` is not sent (as [`Self::with_guild_hall`]).
    #[must_use]
    pub const fn with_travel(mut self, to: MockRedirect) -> Self {
        self.travel = Some(to);
        self
    }

    /// This mock answering `CtoS 142 ObserveGame` as `176`: the `421` to
    /// the game (`142` → `421 Redirect`),
    /// whose map the next connect loads.
    #[must_use]
    pub const fn with_observe(mut self, to: MockRedirect) -> Self {
        self.observe = Some(to);
        self
    }

    /// The server closes the link now, after what is still queued.
    pub fn cut(&mut self) {
        self.pending.push_back(GameUpdate::Closed);
        self.run_clock(false);
    }

    /// The link breaks (a stream error, no close) until the next connect.
    pub const fn break_link(&mut self) {
        self.broken = true;
    }

    /// The script, for a test that changes the server between connects.
    pub fn script_mut(&mut self) -> &mut MockGameScript<W> {
        &mut self.script
    }
}

impl<W: Clone + Send> GameTransport for MockGame<W> {
    type World = W;

    fn set_language(&mut self, language: Option<u8>) {
        self.languages.push(language);
    }

    fn connect(&mut self, handoff: &GameHandoff) -> Result<(), GameIoError> {
        if self.script.refuse_connect {
            return Err(GameIoError::Connect);
        }
        self.connects = self.connects.saturating_add(1);
        self.joined_map_id = Some(handoff.redirect.map_id);
        self.broken = false;
        self.pending.clear();
        let first = self.connects == 1;
        if let Some(mission) = self.script.error_redirect.filter(|_| first) {
            self.pending
                .push_back(GameUpdate::ErrorRedirect { mission });
            return Ok(());
        }
        let map = match (self.travelled.take(), self.script.redirect) {
            (Some(map), _) => map,
            (None, Some(redirect)) if !first => redirect.map,
            _ => self.script.map,
        };
        self.pending.push_back(GameUpdate::MapLoad(map));
        if let Some(blob) = self.char_prefs.clone() {
            // A non-reversible stand-in for the live link's SHA-256 key
            // (`eden_network::digest`, not reachable from this crate): the
            // invented `Guid`'s bytes XOR-folded to one byte.
            let fold = handoff
                .character_guid
                .as_bytes()
                .iter()
                .fold(0u8, |acc, b| acc ^ b);
            self.pending.push_back(GameUpdate::CharPrefs {
                key: format!("mock{fold:02x}"),
                blob: super::PrefsBlob(blob),
            });
        }
        for message in &self.script.world {
            self.pending.push_back(GameUpdate::World(message.clone()));
        }
        if let Some(redirect) = self.script.redirect.filter(|_| first) {
            self.pending.push_back(GameUpdate::Redirect(redirect.to));
            self.run_clock(false);
            return Ok(());
        }
        if self.script.close_after_world {
            self.pending.push_back(GameUpdate::Closed);
        }
        self.run_clock(!self.script.close_after_world);
        Ok(())
    }

    /// The queued updates first; then, with a server clock, the tick due.
    fn poll(&mut self, _wait: Duration) -> Result<Option<GameUpdate<W>>, GameIoError> {
        if self.broken {
            return Err(GameIoError::Stream);
        }
        if let Some(update) = self.pending.pop_front() {
            return Ok(Some(update));
        }
        Ok(self
            .server_clock
            .as_mut()
            .and_then(ServerClock::tick)
            .map(GameUpdate::World))
    }

    fn send_stall_notice(&mut self, notice: StallNotice) -> Result<(), GameIoError> {
        self.stall_notices.push(notice);
        Ok(())
    }

    /// Counted, not kept (the text is the player's) and not echoed: the
    /// mock has no chat. Past the wire bound the link refuses, as the real
    /// one does.
    fn send_chat(&mut self, agent: u32, text: &[u16]) -> Result<(), GameIoError> {
        if text.len() >= crate::chat::compose::WIRE_MAX_UNITS {
            return Err(GameIoError::Refused);
        }
        if self.broken {
            return Err(GameIoError::Stream);
        }
        self.chat_sends.push(ChatSent {
            agent,
            units: text.len(),
        });
        Ok(())
    }

    /// Kept, not answered: the mock has no party.
    fn send_party(&mut self, command: PartyCommand) -> Result<(), GameIoError> {
        self.party_commands.push(command);
        Ok(())
    }

    /// Kept, not answered: the mock casts nothing.
    fn send_skill(&mut self, command: crate::skillbar::SkillbarCommand) -> Result<(), GameIoError> {
        self.skill_commands.push(command);
        Ok(())
    }

    /// Kept; the blob becomes the character's (no reply, as on the wire).
    /// Past 256 bytes the link refuses.
    fn send_char_prefs(&mut self, blob: &[u8]) -> Result<(), GameIoError> {
        if blob.len() > crate::options::save::MAX_CHAR_BLOB {
            return Err(GameIoError::Refused);
        }
        self.char_prefs = Some(blob.to_vec());
        self.char_prefs_sent.push(blob.to_vec());
        Ok(())
    }

    /// `CtoS 176` with a [`Self::with_guild_hall`] answer: the `421` to the
    /// hall; `CtoS 177` with a [`Self::with_travel`] answer: the `421` to
    /// the order's mission; `CtoS 142` with a [`Self::with_observe`] answer.
    /// Every other item order is refused, as before.
    fn send_item(&mut self, command: crate::inventory::ItemOrder) -> Result<(), GameIoError> {
        use crate::game_order::GameOrder;
        use crate::inventory::ItemOrder;
        let answer = match command {
            ItemOrder::Game(GameOrder::TravelGuildHall { .. }) => self.guild_hall,
            ItemOrder::Game(GameOrder::ObserveGame { .. }) => self.observe,
            ItemOrder::Game(GameOrder::TravelMission { mission, .. }) => {
                self.travel.map(|mut to| {
                    to.to.map_id = u32::from(mission);
                    to
                })
            }
            _ => None,
        };
        let Some(redirect) = answer else {
            return Err(GameIoError::Refused);
        };
        self.travelled = Some(redirect.map);
        self.pending.push_back(GameUpdate::Redirect(redirect.to));
        self.run_clock(false);
        Ok(())
    }

    /// The server answers `CtoS 8` by closing, unless the script says not to;
    /// anything still queued is dropped either way.
    fn leave(&mut self) -> Result<(), GameIoError> {
        self.leaves = self.leaves.saturating_add(1);
        self.pending.clear();
        self.run_clock(false);
        if !self.script.ignore_leave {
            self.pending.push_back(GameUpdate::Closed);
        }
        Ok(())
    }

    fn disconnect(&mut self) {
        self.disconnects = self.disconnects.saturating_add(1);
        self.pending.clear();
        self.run_clock(false);
    }
}
