//! The end-to-end pregame flow: portal → auth link → character select → Play
//! → game link → map, driven over three transport seams.
//!
//! ```text
//!   Login ─sign_in─▶ [PortalSignIn] ─Blocked─▶ SecondFactor / ChooseAccount
//!                          │ SignedIn
//!                          ▼
//!                    Session (sans-IO) ◀──bytes──▶ [AuthTransport]
//!   Connecting ─────────── AtoC 3 (login) ─────────▶ CharSelect
//!   CharSelect ─play(i)─▶ CtoA 10, CtoA 41 ─ AtoC 9 ─▶ [GameTransport].connect
//!   Joining ─────────── StoC 405 ────────────────────▶ InWorld { map, spawn }
//!   InWorld ─StoC 421─▶ CtoS 8, [GameTransport].connect (no CtoA) ─▶ Joining
//!   InWorld ─leave_world─▶ CtoS 8 ─▶ LeavingWorld ─ close / 4 s ─▶ CtoA 14 {0} ─▶ CharSelect
//!   CharSelect ─begin_create─▶ CtoA 41 {11} ─ AtoC 9 ─▶ creator link ─ 394 ─▶ Creating
//!                                           ─ AtoC 3 ─▶ CharSelect (PlayRefused)
//!   Creating ─create─▶ CtoS 139 ─ 395 ─▶ Creating (CreateRefused)
//!                               ─ 392 ─▶ CtoA 10 ─ AtoC 3 ─▶ CtoA 14 {1}, 41 ─▶ Joining
//! ```
//!
//! **The live create**: the type
//! picker's choice asks for the creation instance, its game link streams the
//! creation data, the screen's preview and create go out on it, and a
//! created character is selected and played at once, as the client does. The mock
//! server creates with no wire message ([`AuthTransport::creates_offline`]); for
//! it [`Flow::create`] is [`Flow::create_offline`] and [`Flow::begin_create`]
//! sends nothing.
//!
//! **One driver, no threads, no clock of its own.** [`Flow`] calls the
//! transports directly and reads time only through the injected
//! `eden_portal::Clock` (the heartbeat). A caller that must not block — a
//! window — runs it on a worker and exchanges [`FlowUpdate`]s; a test calls
//! [`Flow::pump`] in a loop over the [`mock`] transports and reaches the map
//! with no socket (nothing here dials out on its own; which
//! transport is plugged in is the composition root's decision).
//!
//! **Every failure lands on the login screen**, carrying a [`FlowFailure`]
//! (a kind and at most an error number: no name, token or address). The
//! links are torn down first. A rejected one-time code is one too
//! (`EDEN-3205`): the client takes the refusal as the login's result, which
//! closes the second-factor dialog and shows the login's error box.
//!
//! **Credentials are borrowed, never kept.** [`Flow::sign_in`] takes the
//! login name and the password by value, lends them to the portal for one
//! call and drops them before it returns; the one-time code the same.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use eden_account::msg::atoc::RedirectClientResponse;
use eden_assets::composite::Appearance;
use eden_core::{Classify, OtpCode, Password};
use eden_portal::{Blocked, Progress};

use self::link_log::LinkEnding;
use super::play::{GameHandoff, InstanceAsk};
use super::{
    DeleteOutcome, Directive, HEARTBEAT_INTERVAL, LinkConfig, LinkConfigError, Session,
    SessionError, SessionEvent, SessionState,
};
use crate::args::CharacterName;
use crate::pregame::{CharacterCard, PregameCharacters};
use crate::world::StallNotice;

mod account_link;
mod char_select;
mod creation;
mod game_link;
mod in_world;
mod link_log;
mod login;
pub mod mock;
mod prefs_save;
mod reconnect;
pub mod transport;
mod update;

pub use creation::{CREATE_NOT_BUILT, CREATION_ENTRY_CHAPTER};

pub use reconnect::{RECONNECT_REWRITE, RECONNECT_WINDOW, ReconnectPersist};
pub use update::*;

pub use transport::{
    AuthTransport, CREATION_DYE_SLOTS, CreateRequest, CreatedOnServer, CreationPreview,
    GameIoError, GameRedirect, GameTransport, GameUpdate, InviteName, LinkIoError, MapEntry,
    MoveCommand, PartyCommand, PortalSignIn, PrefsBlob, Received, SiteLinkJob,
};

// `eden-portal`'s types a screen needs, re-exported so a crate with no
// `eden-portal` edge (`eden-ui`, `eden-cli`) can name them: the login name
// `Flow::sign_in` takes and the method a code prompt shows. The password and
// the code are `eden_core`'s. `SystemClock` is the real clock a window's flow
// runs on. Leg A's constructors, for the composition root: loopback-only
// `bootstrap`, and `bootstrap_live` behind `LiveDial`;
// both take the one build id the auth header also sends.
pub use eden_portal::{
    AuthType, Clock, HostConfig, LiveDial, LiveDialRequired, LivePortalClient, LoginName,
    SystemClock, bootstrap as bootstrap_portal, bootstrap_live as bootstrap_portal_live,
};
// [`FlowFailure::Portal`]'s payload, so the screens can name the one they map.
pub use eden_portal::{AccountLinkUrl, Endpoint, ErrInfo, PortalError};
// [`FlowUpdate::GameAccounts`]' rows, for the chooser dialog.
pub use eden_portal::AccountAlias;

/// The most game updates one [`Flow::pump`] drains, so a chatty link cannot
/// starve the auth link's heartbeat.
pub const MAX_GAME_UPDATES_PER_PUMP: usize = 256;

/// How long a world leave waits for the game server's close before closing
/// the link itself: the client waits 4.0 s.
pub const GAME_LEAVE_WAIT: Duration = Duration::from_secs(4);

/// How long the account server may stay silent after character select's
/// `CtoA 53` or a Play before the account link counts as lost (Eden's rule: the
/// client waits for ever). It leaves room for a phone's network to come back
/// and TCP to send again. Not the ping: many a `CtoA 0` draws no `AtoC 0`.
pub const ACCOUNT_ANSWER_WAIT: Duration = Duration::from_secs(10);

/// The net error of a request made with no account link (the client's
/// "cannot connect").
const NO_ACCOUNT_LINK: u32 = 0x3a;

/// A creation instance in flight ([`Flow::begin_create`] to `392`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CreationRun {
    /// The type picker's choice (card 1).
    pvp: bool,
    /// `CtoS 139` is out and unanswered (the screen is disabled; only `395`
    /// re-enables it).
    submitted: bool,
    /// The last preview's `(chapter, profession)` as the screen announced
    /// them; `None` before the entry send.
    previewed: Option<(u8, u8)>,
}

/// The "keep the territory" value.
const TERRITORY_KEEP: i32 = -3;

/// A redirect's `words[1]` as the client passes it: the low byte,
/// sign-extended; `None` for [`TERRITORY_KEEP`].
fn redirect_territory(word: u32) -> Option<i32> {
    let t = i32::from(i8::from_le_bytes([word.to_le_bytes()[0]]));
    (t != TERRITORY_KEEP).then_some(t)
}

/// Makes the account link's configuration, once per sign-in: the private
/// exponent is consumed by each key exchange.
pub type LinkConfigSource = Box<dyn FnMut() -> Result<LinkConfig, LinkConfigError> + Send>;

/// The driver. See the module docs.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent link states: a Play while the timed prompt is open joins with `lost_link` still set"
)]
pub struct Flow<P, A, G: GameTransport, C> {
    portal: P,
    auth: A,
    game: G,
    clock: C,
    link_config: LinkConfigSource,
    session: Option<Session>,
    stage: FlowStage,
    started: Instant,
    heartbeat_due: Option<Instant>,
    /// When a request the server always answers counts as unanswered
    /// ([`ACCOUNT_ANSWER_WAIT`]); any byte from the account link clears it.
    answer_due: Option<Instant>,
    /// The account link was lost in the world, which goes on without it
    /// ([`Self::account_lost`]).
    account_down: bool,
    /// The account link's age and last traffic, for the log of its loss.
    link_times: link_log::LinkTimes,
    game_up: bool,
    /// [`FlowStage::LeavingWorld`]'s deadline for the game server's close.
    leave_due: Option<Instant>,
    /// Retail's process-wide transaction counter, carried from one session
    /// to the next.
    next_trans: u32,
    updates: VecDeque<FlowUpdate<G::World>>,
    /// The client's ring of sent lines.
    sent_ring: [Option<SentChat>; SENT_RING_SLOTS],
    /// The ring's next slot.
    sent_next: usize,
    /// The instance to reconnect to ([`ReconnectRecord`]).
    reconnect: Option<ReconnectRecord>,
    /// A reconnect join is running and has not reached its map: a failure
    /// drops the record.
    reconnecting: bool,
    /// A join this process started ([`Self::keep_reconnect`], a reconnect)
    /// has not reached its map yet: a failure then deletes the record, kept
    /// only for a loss after the map loaded.
    join_unloaded: bool,
    /// The timed prompt is open after an
    /// in-world loss ([`Self::link_lost`]): No (and a Yes with no valid
    /// record) returns to the login, as the client does.
    lost_link: bool,
    /// The record's store ([`Self::with_reconnect_persist`]).
    persist: Option<ReconnectPersist>,
    /// When the record was last written to [`Self::persist`].
    persist_written: Option<Instant>,
    /// The creation instance in flight, if any.
    creating: Option<CreationRun>,
    /// `392`'s character, by roster index, until its select's `AtoC 3`
    /// plays it ([`Session::play_created`]).
    play_created: Option<usize>,
    /// The game link up is the creation instance's.
    creator_link: bool,
    /// The account preference save ([`prefs_save`]).
    prefs_save: prefs_save::PrefsSave,
    /// The live journal, handed to each auth session ([`Self::with_journal`]).
    journal: Option<eden_core::journal::JournalSink>,
    /// Handed to each [`Session`] ([`Self::with_zone_kinds`]).
    zone_kinds: Option<crate::instance::ZoneKinds>,
    /// The costume tables the summary write needs; `None`: it is off
    /// ([`Self::with_summary_write`]).
    summary_write: Option<crate::armory::CostumeSets>,
    /// The session went with an add still out: the next stage is followed by
    /// [`AddKeyOutcome::Unknown`](super::access_key::AddKeyOutcome).
    add_key_lost: bool,
    /// The text language the login server is told ([`Self::set_language`]).
    language: u32,
}

/// `language` if the servers are told of it: the client's 0 to 10 but 7
/// (Simplified Chinese), which it has no text for and never holds. Any other
/// is never sent and leaves the last one told standing.
fn told(language: u32) -> Option<u8> {
    u8::try_from(language).ok().filter(|&l| l <= 10 && l != 7)
}

/// The hair stylist's Transform spends a paid makeover credit: it never goes
/// to a real game server while this switch is off. The mock session takes
/// it regardless.
pub const TRANSFORM_LIVE: bool = false;

/// The mercenary roster's Register and Remove (a remove deletes the
/// mercenary and the items its copies wear on every character): they never
/// go to a real game server while this switch is off. The mock session takes
/// them regardless.
pub const MERCENARY_LIVE: bool = false;

/// The client's reconnect record, kept **in memory**: the instance's handoff
/// (token, mission, mission map, `NetAddress`, player token), the character's
/// `Guid`, and when it was last refreshed. With a [`ReconnectPersist`] it is
/// also kept on disk as the client keeps it (the archive file `0xb` or Eden's
/// own record file, [`super::reconnect_data`]) and so survives a crash; without
/// one it lives as long as the process.
#[derive(Clone, Copy, Debug)]
struct ReconnectRecord {
    redirect: RedirectClientResponse,
    mission_map: Option<u32>,
    character_guid: eden_account::msg::Guid,
    refreshed: Instant,
}

/// The sent-line ring's slots: 16.
pub const SENT_RING_SLOTS: usize = 16;

/// One sent chat line, kept for a re-send. The player's text: `Debug`
/// prints nothing of it.
#[derive(Clone, PartialEq, Eq)]
struct SentChat(Vec<u16>);

impl std::fmt::Debug for SentChat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SentChat([redacted])")
    }
}

impl<P, A, G: GameTransport, C> std::fmt::Debug for Flow<P, A, G, C> {
    /// The stage and the session's own redacted `Debug`; no transport.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Flow")
            .field("stage", &self.stage)
            .field("session", &self.session)
            .field("game_up", &self.game_up)
            .finish_non_exhaustive()
    }
}

impl<P, A, G, C> Flow<P, A, G, C>
where
    P: PortalSignIn,
    A: AuthTransport,
    G: GameTransport,
    C: Clock,
{
    /// A flow at the login screen.
    pub fn new(portal: P, auth: A, game: G, clock: C, link_config: LinkConfigSource) -> Self {
        let started = clock.now();
        Self {
            portal,
            auth,
            game,
            clock,
            link_config,
            session: None,
            stage: FlowStage::Login { failure: None },
            started,
            heartbeat_due: None,
            answer_due: None,
            account_down: false,
            link_times: link_log::LinkTimes::default(),
            game_up: false,
            leave_due: None,
            next_trans: 1,
            updates: VecDeque::new(),
            sent_ring: Default::default(),
            sent_next: 0,
            reconnect: None,
            reconnecting: false,
            join_unloaded: false,
            lost_link: false,
            persist: None,
            persist_written: None,
            creating: None,
            play_created: None,
            creator_link: false,
            prefs_save: prefs_save::PrefsSave::default(),
            journal: None,
            zone_kinds: None,
            summary_write: None,
            add_key_lost: false,
            language: 0,
        }
    }

    /// The text language as the flow starts ([`Self::set_language`]).
    #[must_use]
    pub fn with_language(mut self, language: u32) -> Self {
        let told = told(language);
        if told.is_some() {
            self.language = language;
        }
        self.game.set_language(told);
        self
    }

    /// The auth link's journal (`EDEN_LIVE_JOURNAL`): every session this
    /// flow signs in with reports its messages to `sink`, metadata only.
    #[must_use]
    pub fn with_journal(mut self, sink: eden_core::journal::JournalSink) -> Self {
        self.journal = Some(sink);
        self
    }

    /// The zone kinds (from the game executable) every session takes a Play's `CtoA 41`
    /// game type from (`Session::with_zone_kinds`).
    #[must_use]
    pub fn with_zone_kinds(mut self, kinds: crate::instance::ZoneKinds) -> Self {
        self.zone_kinds = Some(kinds);
        self
    }

    /// Writes the played character's summary at each leave
    /// ([`super::own_summary`]). Without this none is ever sent.
    #[must_use]
    pub fn with_summary_write(mut self) -> Self {
        self.summary_write = Some(crate::armory::CostumeSets::client());
        self
    }

    /// Where the flow is.
    #[must_use]
    pub const fn stage(&self) -> FlowStage {
        self.stage
    }

    /// The server's roster, once the login completed.
    #[must_use]
    pub fn roster(&self) -> Option<&PregameCharacters> {
        self.session.as_ref().and_then(Session::pregame)
    }

    /// Everything that happened since the last call, in order.
    pub fn take_updates(&mut self) -> Vec<FlowUpdate<G::World>> {
        self.updates.drain(..).collect()
    }

    /// Moves the links: the heartbeat if due, one auth receive (waiting at
    /// most `wait`), then every pending game update up to
    /// [`MAX_GAME_UPDATES_PER_PUMP`].
    pub fn pump(&mut self, wait: Duration) {
        if self.session.is_none() {
            return;
        }
        if !self.account_down {
            self.pump_account(wait);
        }
        self.pump_prefs_save();
        self.pump_game();
    }

    /// The session's directives, run; `false`: that failed, and the flow with it.
    fn run_or_fail(&mut self, directives: Vec<Directive>) -> bool {
        match self.run(directives) {
            Ok(()) => true,
            Err(failure) => {
                self.fail(failure);
                false
            }
        }
    }

    /// A session call's answer: its directives run, or its error's failure.
    fn run_answer(&mut self, answer: Result<Vec<Directive>, SessionError>) {
        match answer {
            Ok(directives) => {
                self.run_or_fail(directives);
            }
            Err(error) => self.fail(Self::session_failure(&error)),
        }
    }

    /// Past the e-mail check: the EULA where one is due, else character select.
    fn enter_past_email(&mut self) {
        let eula = self.session.as_ref().and_then(Session::eula_due);
        self.set_stage(eula.map_or(FlowStage::CharSelect, FlowStage::Eula));
    }

    fn drop_game_link(&mut self) {
        self.game.disconnect();
        self.game_up = false;
    }

    fn set_stage(&mut self, stage: FlowStage) {
        self.show_written_summary(stage);
        if self.stage != stage {
            self.stage = stage;
            self.updates.push_back(FlowUpdate::Stage(stage));
        }
        // After the stage, so the screen it leads to tells it last.
        if std::mem::take(&mut self.add_key_lost) {
            use super::access_key::AddKeyOutcome;
            self.updates
                .push_back(FlowUpdate::KeyAdded(AddKeyOutcome::Unknown));
        }
    }

    /// Both links down, then the login screen with `failure`.
    fn fail(&mut self, failure: FlowFailure) {
        tracing::warn!(%failure, code = failure.code(), "session flow: back to the login screen");
        // A join that never reached its map (a failed reconnect, a game
        // connect that never succeeds, a link closed before the map) leaves no
        // record: the next sign-in offers nothing.
        let unloaded = std::mem::take(&mut self.join_unloaded);
        if std::mem::take(&mut self.reconnecting) || unloaded {
            self.reconnect = None;
            self.delete_persisted();
        }
        self.teardown();
        self.set_stage(FlowStage::Login {
            failure: Some(failure),
        });
    }

    fn teardown(&mut self) {
        self.leave_due = None;
        // The timed prompt belongs to this sign-in: a later sign-in's
        // untimed offer must not take its No as the lost link's (the login).
        self.lost_link = false;
        self.join_unloaded = false;
        self.creating = None;
        self.play_created = None;
        self.creator_link = false;
        if self.game_up {
            self.drop_game_link();
        }
        if let Some(session) = self.session.take() {
            self.next_trans = session.next_transaction();
            // An add still out: its answer will never come.
            self.add_key_lost |= session.add_key_out();
            self.auth.disconnect();
        }
        self.heartbeat_due = None;
        self.answer_due = None;
        self.account_down = false;
        self.prefs_save.clear();
    }

    /// A refusal keeps its number; everything else is `AuthProtocol`, and
    /// the cause is logged here because `AuthProtocol` carries none (every
    /// `SessionError` text is structural: opcodes, lengths, offsets).
    fn session_failure(error: &SessionError) -> FlowFailure {
        match error {
            SessionError::LoginRefused { error } => FlowFailure::LoginRefused { error: *error },
            SessionError::LoginBlocked {
                error,
                value,
                reason,
            } => FlowFailure::LoginBlocked {
                error: *error,
                value: *value,
                reason: *reason,
            },
            SessionError::SelectRefused { error } | SessionError::InstanceRefused { error, .. } => {
                FlowFailure::SelectRefused { error: *error }
            }
            _ => {
                tracing::warn!(%error, ?error, "session flow: the account session broke protocol");
                FlowFailure::AuthProtocol
            }
        }
    }
}

#[cfg(test)]
mod tests;
