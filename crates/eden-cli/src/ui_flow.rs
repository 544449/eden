//! `EDEN_FLOW`: the pregame screens driven by the session flow
//! (`eden_client::session::flow`) instead of the fixture roster.
//!
//! ```text
//! EDEN_UI_PREGAME=1 EDEN_FLOW=mock|mock-otp|mock-accounts [EDEN_FLOW_MAP=<file id>,<x>,<y>] eden-cli
//! ```
//!
//! - `mock`: the offline transports — [`MockPortal`] (password
//!   [`MOCK_PASSWORD`], any account name), [`MockAuthServer`] serving the demo
//!   roster's looks under invented names, [`MockGame`] answering Play with one
//!   `StoC 405`. **Nothing opens a socket**.
//! - `mock-otp`: the same, and the portal asks for a one-time code
//!   ([`MOCK_OTP`]).
//! - `mock-accounts`: the same as `mock`, and the login has
//!   [`eden_base::flow_mode::MOCK_GAME_ACCOUNTS`] game accounts, so the portal offers the
//!   `ChooseAccount` dialog (`eden_ui::game::screens::choose_account`).
//! - `live`: the real adapters ([`adapters`]) over one TCP transport
//!   ([`live`]): every input a live run needs is resolved and checked first
//!   (the executable and its build, the system-`Guid` record, the `CtoA 1`
//!   names), and only then the permit is asked for —
//!   `LiveDial::from_selection`, whose one call site is [`live`]. Only
//!   `main` runs a live connection (`EDEN_FLOW=live`).
//!
//! The flow runs on its own thread ([`FlowHost`]); the window sends it
//! [`FlowCommand`]s and drains its updates once per frame, so no portal or
//! socket wait ever stalls a frame. The worker also keeps the drawn world
//! ([`world_feed`]) the game link's messages build, and sends its stall
//! notices on the game link — the only sender of `CtoS 12`/`13`.
//!
//! # Into the world: one window ([`crate::shell`])
//!
//! The shell owns the flow ([`FlowHost`]) and hosts the pregame screens or
//! the map viewer in ONE window, as the client rebuilds its frames in place
//! (the switch to character select). The
//! screens hold a [`SessionLink`]: the commands they send and the updates
//! the shell hands them. The drawn world is kept on the flow's worker
//! ([`world_feed`]).
//!
//! Eden-original; no reference-project provenance.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

pub(crate) use crate::map_load::loaders::world_loaders;
#[cfg(test)]
use crate::map_load::loaders::world_loaders_from;
pub(crate) use crate::world_types::PlayedCard;
use eden_client::PregameCharacters;
use eden_client::session::flow::mock::{
    MockAuthScript, MockAuthServer, MockCharacter, MockGame, MockGameScript, MockPortal,
    MockPortalScript, mock_flow, mock_world, mock_world_kinds,
};
use eden_client::session::flow::{
    AuthTransport, Clock, Flow, FlowFailure, FlowStage, FlowUpdate, GameTransport, LoginName,
    MapEntry, PartyCommand, PortalSignIn, SystemClock,
};
use eden_client::world::WorldEvent;
use eden_core::{OtpCode, Password};

pub(crate) mod adapters;
pub(crate) mod journal;
pub(crate) mod live;
pub(crate) mod mock_hud;
pub(crate) use eden_session::session_world;
pub(crate) use eden_session::world_feed;

#[cfg(test)]
mod container_world;
#[cfg(test)]
mod loopback_tests;

#[cfg(test)]
pub(crate) use eden_base::flow_mode::MOCK_GAME_ACCOUNTS;
pub(crate) use eden_base::flow_mode::mock_flow as mock_requested;
pub(crate) use eden_base::flow_mode::{FLOW_ENV, FlowMode, FlowRefusal, launched, requested};
use session_world::SessionWorld;
use world_feed::WorldFeed;

/// The mock game's map: `<file id>,<x>,<y>`.
pub(crate) const FLOW_MAP_ENV: &str = "EDEN_FLOW_MAP";

/// The one password [`MockPortal`] accepts in the demo.
pub(crate) const MOCK_PASSWORD: &str = "eden";
/// The one-time code `mock-otp` asks for.
pub(crate) const MOCK_OTP: &str = "000000";
/// The mock game's default map: file id and spawn.
const DEFAULT_MAP: MapEntry = MapEntry {
    map_file_id: 214_476,
    spawn: [-8329.79, 14504.88],
    plane: 0,
};

/// How long the worker waits for a command before pumping the links again.
const PUMP_INTERVAL: Duration = Duration::from_millis(15);

/// The longest the program's exit waits for the flow's goodbye
/// ([`FlowHost::goodbye`]). Retail's Alt+F4 does not wait at all; Eden's
/// bound only keeps a stuck socket from holding the close. Eden-chosen.
const GOODBYE_WAIT: Duration = Duration::from_secs(1);

/// Why a [`FlowHost`] did not start.
#[derive(Debug)]
pub(crate) enum FlowStartError {
    /// The live flow is refused ([`live::LiveRefusal`]).
    Live(live::LiveRefusal),
    /// The worker thread would not start.
    Worker(std::io::Error),
}

impl std::fmt::Display for FlowStartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Live(refusal) => refusal.fmt(f),
            Self::Worker(error) => write!(f, "the session flow's thread will not start: {error}"),
        }
    }
}

/// A command from the screens. `Debug` names the kind only.
#[allow(
    clippy::large_enum_variant,
    reason = "ItemOrder carries the guild MOTD's fixed buffer (GameOrder::GuildSetMotd)"
)]
pub(crate) enum FlowCommand {
    /// Log In.
    SignIn(LoginName, Password),
    /// The one-time code, and the second-factor dialog's "Remember this network"
    /// (`allowlistIp`).
    Code(OtpCode, bool),
    /// The second-factor dialog's Cancel, the
    /// account chooser's, and the "connecting" box's (`Flow::cancel`).
    CancelCode,
    /// The forced rename of roster `slot` to the
    /// typed `name` (`Flow::rename`, `CtoA 42`). Content: never logged.
    Rename {
        /// The roster card.
        slot: usize,
        /// The typed units.
        name: Vec<u16>,
        /// The paid rename (`CtoA 55`).
        paid: bool,
    },
    /// The validation dialog's continue,
    /// resend and Cancel (`Flow::email_continue` / `email_resend` /
    /// `email_logout`).
    EmailContinue,
    /// The resend.
    EmailResend,
    /// The logout.
    EmailLogout,
    /// The EULA dialog's Accept (`Flow::accept_eula`).
    AcceptEula,
    /// Its Decline (`Flow::decline_eula`).
    DeclineEula,
    /// The reconnect prompt's Yes / No
    /// (`Flow::answer_reconnect`).
    ReconnectAnswer(bool),
    /// The account chooser's pick, by its index in the portal's
    /// order (`Flow::choose_account`). An index, never a name.
    ChooseAccount(usize),
    /// Play roster slot `n`, online (the list's item 0).
    Play(usize),
    /// Play `slot` with the character select's `StatusOverride`
    /// pick (player status; `Flow::play_with_status`).
    PlayWith {
        /// The roster slot.
        slot: usize,
        /// The picked status.
        status: u32,
        /// Preferences 4/3 (territory, language) as the Options
        /// model holds them, for Play's district in place of the login
        /// blob's (`Flow::set_district_prefs`); `None` keeps the blob's.
        district: Option<(u32, u32)>,
    },
    /// Delete roster slot `n`.
    Delete(usize),
    /// The account-create screen's key check
    /// (`Flow::check_access_key`). Account data: `Debug` names the kind;
    /// zeroed after the check.
    CheckAccessKey(String),
    /// The account-create screen closed
    /// (`Flow::end_access_key_check`).
    EndAccessKeyCheck,
    /// Edit Account's key check on the logged-in link (`Flow::check_key`).
    /// Account data: `Debug` names the kind; zeroed after the send.
    EditKeyCheck(String),
    /// Edit Account's add on the logged-in link (`Flow::add_key`). Account
    /// data as above.
    EditKeyAdd {
        /// The key.
        key: String,
        /// The add's flag (after the overlap box's Yes).
        force: bool,
    },
    /// Edit Account's Manage Account / Account Deletion
    /// (`Flow::site_link_job`, run on a thread of its own: [`ask_site_link`]).
    AccountSiteLink {
        /// The screens' number for the request, given back with its answer.
        request: u32,
        /// Account Deletion.
        delete: bool,
    },
    /// The type picker's choice (`Flow::begin_create`): a live session asks
    /// for the creation instance; the mock server sends nothing.
    CreateBegin {
        /// Card 1, a `PvP`-only character.
        pvp: bool,
    },
    /// The create screen's look changed (`Flow::send_creation_preview`).
    CreatePreview {
        /// The appearance read.
        appearance: u32,
        /// The screen's chapter (at least 1).
        chapter: u8,
        /// The starter dye.
        dye: u8,
    },
    /// Create (`Flow::create`; on the mock server `Flow::create_offline`):
    /// the typed name's units (the player's: never printed), the new card's
    /// look and the beta boxes' `createFlags`.
    Create {
        /// The typed name.
        name: Vec<u16>,
        /// The look.
        card: eden_client::CharacterCard,
        /// `createFlags`.
        flags: u8,
    },
    /// The create screen's cancel (`Flow::cancel_create`).
    CreateCancel,
    /// The character-select screen was built (`CtoA 53`).
    CharSelectShown,
    /// The player leaves the world for character select
    /// (`Flow::leave_world`; the logout dialog's Character Select).
    LeaveWorld,
    /// A chat line, `CtoS 100` (`Flow::send_chat`): the composed text and
    /// the agent id of a `/` line. The text is the player's: never printed.
    Chat {
        /// The agent id field.
        agent: u32,
        /// The composed line.
        text: Vec<u16>,
    },
    /// The party window's command (`Flow::send_party`).
    Party(PartyCommand),
    /// The skillbar's command (`Flow::send_skill`).
    Skill(eden_client::skillbar::SkillbarCommand),
    /// The inventory's order (`Flow::send_item`).
    Item(eden_client::inventory::ItemOrder),
    /// The cinematic skip button, `CtoS 99` (`Flow::send_cinematic_abort`):
    /// the player's own press only.
    CinematicSkip,
    /// An account or playing-character pref changed (`Flow::save_prefs`):
    /// the Options model as it now stands; the flow uploads it 3 s after the
    /// first change.
    SavePrefs(crate::options::PrefsChange),
    /// A client window placed (`Flow::save_account_windows`): every
    /// account window's `'w'` entry; the flow uploads 30 s after the first
    /// change.
    SaveWindows(Vec<eden_client::prefs::windows::WireWindow>),
    /// The friends window's status selector (`Flow::set_player_status`):
    /// `CtoA 14 SetPlayerStatus` with the chosen player status.
    PlayerStatus(u32),
    /// The text language changed (`Flow::set_language`): `CtoA 22`.
    Language(u32),
    /// The friends window's add / remove / move / rename
    /// (`Flow::send_friend`): `CtoA 26` / `12` / `27`.
    Friend(eden_client::friends::FriendSend),
    /// The observer's leave (`Flow::redirect_mission`): `CtoA 41`.
    RedirectMission(eden_client::maps::world_map::district::District),
    /// The guild hall while observing (`Flow::redirect_guild_hall`): `CtoA
    /// 37` with the guild's `Guid` ([`FlowCommand::map_select`]).
    RedirectGuildHall(eden_link::guild::Guid),
    /// A district list's open (`Flow::query_instance_count`): `CtoA 11
    /// QueryInstanceCount`.
    QueryInstanceCount {
        /// The mission.
        mission: u32,
        /// The territory.
        territory: i32,
        /// The zone's game type.
        game_type: u32,
    },
    /// Log Out.
    SignOut,
    /// The program exits: Log Out's goodbye, then the worker ends
    /// ([`FlowHost::goodbye`]).
    Exit,
}

impl FlowCommand {
    /// The map select's branch for an order the UI
    /// gave: while observing, the guild hall is the guild-hall redirect
    /// (`CtoA 37`), never `CtoS 176`, and a mission is the mission redirect
    /// with the mission's same four fields (`CtoA 41`), never `CtoS 177`. The
    /// `177`'s bytes widen back losslessly: territory and language are small
    /// signed values (−2 international, −3 current, −1 any language).
    pub(crate) fn map_select(command: &eden_client::inventory::ItemOrder, observing: bool) -> Self {
        use eden_client::game_order::GameOrder;
        use eden_client::inventory::ItemOrder;
        match *command {
            ItemOrder::Game(GameOrder::TravelGuildHall { guild, .. }) if observing => {
                tracing::info!("observer: guild hall travel is CtoA 37, not CtoS 176");
                Self::RedirectGuildHall(eden_link::guild::Guid::new(guild.0))
            }
            ItemOrder::Game(GameOrder::TravelMission {
                mission,
                territory,
                district,
                language,
                ..
            }) if observing => {
                tracing::info!(mission, "observer: mission travel is CtoA 41, not CtoS 177");
                Self::RedirectMission(eden_client::maps::world_map::district::District {
                    mission: u32::from(mission),
                    territory: i32::from(territory.cast_signed()),
                    language: i32::from(language.cast_signed()).cast_unsigned(),
                    district: u32::from(district),
                })
            }
            command => Self::Item(command),
        }
    }
}

impl FlowCommand {
    /// The worker's stage while it carries this command out, as the stall watchdog
    /// names it (`crate::frame_watch::flow_busy`).
    const fn stage(&self) -> &'static str {
        match self {
            Self::SignIn(..) => "flow: SignIn (the portal sign-in, then the account link)",
            Self::Code(..) => "flow: Code (the portal's one-time code)",
            Self::CancelCode => "flow: CancelCode",
            Self::Rename { .. } => "flow: Rename",
            Self::AcceptEula => "flow: AcceptEula",
            Self::ReconnectAnswer(_) => "flow: ReconnectAnswer",
            Self::EmailContinue => "flow: EmailContinue",
            Self::EmailResend => "flow: EmailResend",
            Self::EmailLogout => "flow: EmailLogout",
            Self::DeclineEula => "flow: DeclineEula",
            Self::ChooseAccount(_) => "flow: ChooseAccount (the portal's account choice)",
            Self::Play(_) | Self::PlayWith { .. } => "flow: Play",
            Self::Delete(_) => "flow: Delete",
            Self::CheckAccessKey(_) => "flow: CheckAccessKey",
            Self::EndAccessKeyCheck => "flow: EndAccessKeyCheck",
            Self::EditKeyCheck(_) => "flow: EditKeyCheck",
            Self::EditKeyAdd { .. } => "flow: EditKeyAdd",
            Self::AccountSiteLink { .. } => "flow: AccountSiteLink",
            Self::CreateBegin { .. } => "flow: CreateBegin",
            Self::CreatePreview { .. } => "flow: CreatePreview",
            Self::Create { .. } => "flow: Create",
            Self::CreateCancel => "flow: CreateCancel",
            Self::CharSelectShown => "flow: CharSelectShown",
            Self::LeaveWorld => "flow: LeaveWorld",
            Self::Chat { .. } => "flow: Chat",
            Self::Party(_) => "flow: Party",
            Self::Skill(_) => "flow: Skill",
            Self::Item(_) => "flow: Item",
            Self::CinematicSkip => "flow: CinematicSkip",
            Self::SavePrefs(_) => "flow: SavePrefs",
            Self::SaveWindows(_) => "flow: SaveWindows",
            Self::PlayerStatus(_) => "flow: PlayerStatus",
            Self::Language(_) => "flow: Language",
            Self::Friend(_) => "flow: Friend",
            Self::RedirectMission(_) => "flow: RedirectMission",
            Self::RedirectGuildHall(_) => "flow: RedirectGuildHall",
            Self::QueryInstanceCount { .. } => "flow: QueryInstanceCount",
            Self::SignOut => "flow: SignOut",
            Self::Exit => "flow: Exit",
        }
    }
}

impl std::fmt::Debug for FlowCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SignIn(..) => f.write_str("SignIn"),
            Self::Code(..) => f.write_str("Code"),
            Self::CancelCode => f.write_str("CancelCode"),
            Self::Rename { slot, .. } => write!(f, "Rename {{ slot: {slot}, .. }}"),
            Self::AcceptEula => f.write_str("AcceptEula"),
            Self::ReconnectAnswer(yes) => write!(f, "ReconnectAnswer({yes})"),
            Self::EmailContinue => f.write_str("EmailContinue"),
            Self::EmailResend => f.write_str("EmailResend"),
            Self::EmailLogout => f.write_str("EmailLogout"),
            Self::DeclineEula => f.write_str("DeclineEula"),
            Self::ChooseAccount(index) => write!(f, "ChooseAccount({index})"),
            Self::Play(slot) => write!(f, "Play({slot})"),
            Self::PlayWith {
                slot,
                status,
                district,
            } => write!(f, "PlayWith({slot}, {status}, {district:?})"),
            Self::Delete(slot) => write!(f, "Delete({slot})"),
            Self::CheckAccessKey(_) => f.write_str("CheckAccessKey"),
            Self::EndAccessKeyCheck => f.write_str("EndAccessKeyCheck"),
            Self::EditKeyCheck(_) => f.write_str("EditKeyCheck"),
            Self::EditKeyAdd { force, .. } => write!(f, "EditKeyAdd({force})"),
            Self::AccountSiteLink { request, delete } => {
                write!(f, "AccountSiteLink({request}, {delete})")
            }
            Self::CreateBegin { pvp } => write!(f, "CreateBegin({pvp})"),
            Self::CreatePreview { .. } => f.write_str("CreatePreview"),
            Self::Create { flags, .. } => write!(f, "Create(flags {flags})"),
            Self::CreateCancel => f.write_str("CreateCancel"),
            Self::CharSelectShown => f.write_str("CharSelectShown"),
            Self::LeaveWorld => f.write_str("LeaveWorld"),
            Self::Chat { .. } => f.write_str("Chat"),
            Self::Party(command) => write!(f, "Party({command:?})"),
            Self::Skill(command) => write!(f, "Skill({command:?})"),
            Self::Item(command) => write!(f, "Item({command:?})"),
            Self::CinematicSkip => f.write_str("CinematicSkip"),
            Self::SavePrefs(_) => f.write_str("SavePrefs"),
            Self::SaveWindows(w) => write!(f, "SaveWindows({})", w.len()),
            Self::PlayerStatus(status) => write!(f, "PlayerStatus({status})"),
            Self::Language(language) => write!(f, "Language({language})"),
            Self::Friend(send) => write!(f, "Friend({send:?})"),
            Self::RedirectMission(to) => write!(f, "RedirectMission({})", to.mission),
            Self::RedirectGuildHall(_) => f.write_str("RedirectGuildHall"),
            Self::QueryInstanceCount {
                mission, territory, ..
            } => write!(f, "QueryInstanceCount({mission}, {territory})"),
            Self::SignOut => f.write_str("SignOut"),
            Self::Exit => f.write_str("Exit"),
        }
    }
}

/// The flow on its own thread. Dropped, it says the goodbye first
/// ([`Self::goodbye`]).
#[derive(Debug)]
pub(crate) struct FlowHost {
    commands: Sender<FlowCommand>,
    updates: Receiver<FlowUpdate<WorldEvent>>,
    /// Disconnects when the worker has ended (its sender is dropped last).
    ended: Receiver<()>,
    /// The game link's chat, when the flow has a link (`crate::chat_feed`).
    chat: Option<crate::chat_feed::ChatInbox>,
    /// The game link's party feed, when the flow has a link
    /// (`crate::party_feed`).
    party: Option<crate::party_feed::PartyInbox>,
    /// The game link's skill feed, when the flow has a link
    /// (`crate::skill_feed`).
    skills: Option<crate::skill_feed::SkillInbox>,
    /// The game link's buff feed, when the flow has a link
    /// (`crate::effect_feed`).
    buffs: Option<crate::effect_feed::BuffInbox>,
    /// The game link's inventory feed, when the flow has a link
    /// (`crate::inventory_feed`).
    items: Option<crate::inventory_feed::ItemInbox>,
    /// The drawn world the worker builds, for the viewer.
    world: SessionWorld,
    /// The offline flow's player agent: the mock server sends no `409
    /// MapData`, so the shell names the controlled agent itself
    /// ([`Self::offline_player`]).
    offline_player: Option<u32>,
    /// The offline flow: [`Self::world_entered`] queues `mock_hud`'s feed.
    mock_hud: bool,
    /// The live session's web-feed drivers while no world shows
    /// (empty offline; [`Self::with_web_feeds`]).
    web_feeds: crate::web_feeds::host::WebFeeds,
}

impl FlowHost {
    /// `mode`'s flow: [`Self::mock`] over `roster` and `map`, or
    /// [`live::live_host`].
    ///
    /// # Errors
    ///
    /// [`FlowStartError`].
    pub(crate) fn start(
        mode: FlowMode,
        roster: &PregameCharacters,
        map: MapEntry,
    ) -> Result<Self, FlowStartError> {
        match mode {
            FlowMode::Mock { otp, accounts } => {
                Self::mock(otp, accounts, roster, map).map_err(FlowStartError::Worker)
            }
            FlowMode::Live => live::live_host(),
        }
    }

    /// Runs `flow` on a worker thread, building `world` (shared with the
    /// viewer, [`Self::world`]). `runtime`, when the transports need one, is
    /// the worker's to drop after the flow's goodbye.
    ///
    /// # Errors
    ///
    /// The worker thread would not start.
    pub(crate) fn spawn<P, A, G, C>(
        flow: Flow<P, A, G, C>,
        runtime: Option<tokio::runtime::Runtime>,
        world: SessionWorld,
    ) -> std::io::Result<Self>
    where
        P: PortalSignIn + 'static,
        A: AuthTransport + 'static,
        G: GameTransport<World = WorldEvent> + 'static,
        C: Clock + Send + 'static,
    {
        let (commands, inbox) = channel();
        let (outbox, updates) = channel();
        let (ending, ended) = channel::<()>();
        let feed = WorldFeed::reading_maps().sharing(world.clone());
        std::thread::Builder::new()
            .name("session-flow".to_owned())
            .spawn(move || {
                let (mut flow, mut feed) = (flow, feed);
                // A panic (graviola's CPU assert was one)
                // sends the screens back to the login screen, never in
                // silence, and the same worker signs the flow out (links
                // torn down, `Flow::sign_out`) and serves the next Log In.
                // A panic in that reset ends the worker.
                loop {
                    let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        work(&mut flow, &mut feed, &inbox, &outbox);
                    }));
                    if run.is_ok() {
                        break;
                    }
                    let reset = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        flow.sign_out();
                        // Its `Login { failure: None }`: the screens hear
                        // the failure instead.
                        drop(flow.take_updates());
                    }));
                    worker_panicked(&outbox, reset.is_ok());
                    if reset.is_err() {
                        break;
                    }
                }
                drop(runtime);
                drop(ending);
            })?;
        Ok(Self {
            commands,
            updates,
            ended,
            chat: None,
            party: None,
            skills: None,
            buffs: None,
            items: None,
            world,
            offline_player: None,
            mock_hud: false,
            web_feeds: crate::web_feeds::host::WebFeeds::default(),
        })
    }

    /// The world opened: the offline flow queues its HUD feed (`mock_hud`)
    /// for the world host's next frame; a live flow has its link's.
    pub(crate) fn world_entered(&self) {
        if !self.mock_hud {
            return;
        }
        if let Some(party) = &self.party {
            party.extend(mock_hud::party());
        }
        if let Some(skills) = &self.skills {
            skills.extend(mock_hud::skills());
        }
        if let Some(items) = &self.items {
            items.extend(mock_hud::items());
        }
        self.world.apply_guild(&mock_hud::guild());
        self.world.push_map_messages([mock_hud::mission_bits(
            crate::maps_hud::map_tables().zones.len(),
        )]);
    }

    /// The session's drawn world, for the viewer (`session_world`).
    pub(crate) fn world(&self) -> SessionWorld {
        self.world.clone()
    }

    /// The offline flow's player agent (`MOCK_PLAYER_AGENT`); `None` on a
    /// live flow, whose link sends `409 MapData`.
    pub(crate) const fn offline_player(&self) -> Option<u32> {
        self.offline_player
    }

    /// This host with the game link's chat feed.
    #[must_use]
    pub(crate) fn with_chat(mut self, chat: crate::chat_feed::ChatInbox) -> Self {
        self.chat = Some(chat);
        self
    }

    /// The chat messages finalized since the last call; none without a link
    /// (tests: the player rows queued with them go).
    #[cfg(test)]
    pub(crate) fn take_chat(&self) -> Vec<eden_link::game::ChatMessage> {
        self.chat
            .as_ref()
            .map_or_default(crate::chat_feed::ChatInbox::take)
    }

    /// The chat feed since the last call — the finalized messages and the
    /// player rows that name their senders, in order; none without a link.
    pub(crate) fn take_chat_feed(&self) -> Vec<crate::chat_feed::ChatFeedItem> {
        self.chat
            .as_ref()
            .map_or_default(crate::chat_feed::ChatInbox::take_feed)
    }

    /// This host with the game link's party feed.
    #[must_use]
    pub(crate) fn with_party(mut self, party: crate::party_feed::PartyInbox) -> Self {
        self.party = Some(party);
        self
    }

    /// This host with the game link's skill feed.
    #[must_use]
    pub(crate) fn with_skills(mut self, skills: crate::skill_feed::SkillInbox) -> Self {
        self.skills = Some(skills);
        self
    }

    /// This host with the game link's buff feed.
    #[must_use]
    pub(crate) fn with_buffs(mut self, buffs: crate::effect_feed::BuffInbox) -> Self {
        self.buffs = Some(buffs);
        self
    }

    /// This host with the game link's inventory feed.
    #[must_use]
    pub(crate) fn with_items(mut self, items: crate::inventory_feed::ItemInbox) -> Self {
        self.items = Some(items);
        self
    }

    /// This host with the live session's web-feed drivers.
    #[must_use]
    pub(crate) fn with_web_feeds(mut self, feeds: crate::web_feeds::host::WebFeeds) -> Self {
        self.web_feeds = feeds;
        self
    }

    /// The web-feed drivers, lent to the world UI while a world
    /// shows; the host keeps none meanwhile.
    pub(crate) fn take_web_feeds(&mut self) -> crate::web_feeds::host::WebFeeds {
        std::mem::take(&mut self.web_feeds)
    }

    /// The web-feed drivers back from the world UI.
    pub(crate) fn set_web_feeds(&mut self, feeds: crate::web_feeds::host::WebFeeds) {
        self.web_feeds = feeds;
    }

    /// The inventory messages since the last call; none without a link.
    pub(crate) fn take_items(&self) -> Vec<eden_link::game::ItemMessage> {
        self.items
            .as_ref()
            .map_or_default(crate::inventory_feed::ItemInbox::take)
    }

    /// The buff messages since the last call; none without a link.
    pub(crate) fn take_buffs(&self) -> Vec<eden_link::game::BuffMessage> {
        self.buffs
            .as_ref()
            .map_or_default(crate::effect_feed::BuffInbox::take)
    }

    /// The skill messages since the last call; none without a link.
    pub(crate) fn take_skills(&self) -> Vec<eden_link::game::SkillMessage> {
        self.skills
            .as_ref()
            .map_or_default(crate::skill_feed::SkillInbox::take)
    }

    /// The party feed since the last call; none without a link.
    pub(crate) fn take_party(&self) -> Vec<crate::party_feed::PartyFeedItem> {
        self.party
            .as_ref()
            .map_or_default(crate::party_feed::PartyInbox::take)
    }

    /// The offline flow over `roster`'s looks (the fixture roster's cards,
    /// renamed: a card's own name is unreadable).
    ///
    /// # Errors
    ///
    /// The worker thread would not start.
    fn mock(
        otp: bool,
        accounts: u32,
        roster: &PregameCharacters,
        map: MapEntry,
    ) -> std::io::Result<Self> {
        let portal = MockPortal::new(MockPortalScript {
            password: MOCK_PASSWORD.to_owned(),
            otp: otp.then(|| MOCK_OTP.to_owned()),
            game_accounts: accounts,
        });
        let auth = MockAuthServer::new(MockAuthScript {
            roster: mock_roster(roster),
            // An invented account blob, so an Options change uploads.
            account_prefs: Some(eden_client::options::save::AccountBlob::invented().encode()),
            ..MockAuthScript::default()
        });
        // The mock server's world (agents to draw, `mock_world`) and what
        // its tags draw as: the player as the first card's appearance.
        let game = MockGame::new(MockGameScript {
            map,
            world: mock_world(map.spawn),
            close_after_world: false,
            refuse_connect: false,
            ignore_leave: false,
            redirect: None,
            error_redirect: None,
        })
        .with_guild_hall(mock_hud::guild_hall(map))
        // The world map's and the district list's `CtoS 177`.
        .with_travel(mock_hud::travel(map))
        // The observer window's `CtoS 142`.
        .with_observe(mock_hud::observe(map))
        // An invented character blob, so a weapon-set change sends `CtoS 0x45`.
        .with_char_prefs(eden_client::options::save::PrefBlob::invented_char().encode())
        // The server's `30 Advance` ticks: without them the drawn world's
        // clock stops 3.25 s in (the tracker's elapsed-time adjustment) and the
        // player's walk and clicks never move it.
        .with_server_clock(SystemClock, |delta_ms| WorldEvent::Advance { delta_ms });
        let world = SessionWorld::default();
        let appearance = roster
            .characters()
            .first()
            .map_or(0, |card| card.appearance_word);
        let kinds = mock_world_kinds(appearance);
        // The mock's agents have no records' names; a tag shows what their
        // kinds are (`synthetic_name`), as the offline set's do.
        world.insert_names(
            kinds
                .iter()
                .map(|(model_id, kind)| session_world::NameRecord::Class {
                    model_id: *model_id,
                    name: eden_client::agent_text::names::synthetic_name(kind),
                }),
        );
        world.insert_kinds(kinds);
        // The HUD feeds the mock link does not carry (`mock_hud`).
        let mut host = Self::spawn(mock_flow(portal, auth, game, SystemClock), None, world)?
            .with_party(crate::party_feed::PartyInbox::default())
            .with_skills(crate::skill_feed::SkillInbox::default())
            .with_items(crate::inventory_feed::ItemInbox::default());
        host.mock_hud = true;
        host.offline_player = Some(eden_client::session::flow::mock::MOCK_PLAYER_AGENT.0);
        // The mock link sends no `34 Reporter`: its player is the drawn
        // world's local player all the same (`mock_hud::party`'s `34`).
        host.world
            .set_controlled(eden_client::session::flow::mock::MOCK_PLAYER_AGENT.0);
        // Nor an `89`: its player is the first card's look all the same, so it
        // is dressed and the Armory previews on it (`armory_view`).
        host.world.set_player(
            eden_client::session::flow::mock::MOCK_PLAYER_MODEL_ID,
            eden_client::session::flow::mock::MOCK_PLAYER_AGENT.0,
            appearance,
        );
        Ok(host)
    }

    /// Queues a command. A worker that is gone drops it (its last update said
    /// why). The offline flow answers the guild window's sends itself
    /// (`mock_hud::guild_answer`): the mock link carries no guild messages.
    pub(crate) fn send(&self, command: FlowCommand) {
        if self.mock_hud
            && let FlowCommand::Item(eden_client::inventory::ItemOrder::Game(order)) = &command
            && mock_hud::guild_trans(order).is_some()
        {
            let answer = self
                .world
                .with_guild(|table| mock_hud::guild_answer(order, table))
                .flatten()
                .unwrap_or_default();
            self.world.apply_guild(&answer);
            return;
        }
        // The offline flow: the mock server's answers to a template's
        // orders (`mock_hud::answer`).
        if self.mock_hud
            && let FlowCommand::Item(item) = &command
        {
            let (skills, items) = mock_hud::answer(item);
            if let Some(inbox) = self.skills.as_ref().filter(|_| !skills.is_empty()) {
                inbox.extend(skills);
            }
            if let Some(inbox) = self.items.as_ref().filter(|_| !items.is_empty()) {
                inbox.extend(items);
            }
        }
        // And to the skill bar's `92` (`mock_hud::answer_skill`).
        if self.mock_hud
            && let FlowCommand::Skill(skill) = &command
            && let Some(inbox) = self.skills.as_ref()
        {
            inbox.extend(mock_hud::answer_skill(skill));
        }
        let _ = self.commands.send(command);
    }

    /// Every update since the last call.
    pub(crate) fn drain(&self) -> Vec<FlowUpdate<WorldEvent>> {
        self.updates.try_iter().collect()
    }

    /// A sender of commands to this flow, for screens a shell hosts.
    pub(crate) fn commands(&self) -> Sender<FlowCommand> {
        self.commands.clone()
    }

    /// The program's exit (the window's close, retail's Alt+F4): Log Out's
    /// goodbye — `CtoS 8` from the world, then `CtoA 14`, `13`, both links
    /// closed, no 4 s leave wait — and the worker ends. Waits at most
    /// [`GOODBYE_WAIT`]; `true` when the worker ended in time. Its last
    /// updates stay readable ([`Self::drain`]).
    pub(crate) fn goodbye(&self) -> bool {
        self.send(FlowCommand::Exit);
        !matches!(
            self.ended.recv_timeout(GOODBYE_WAIT),
            Err(RecvTimeoutError::Timeout)
        )
    }
}

impl Drop for FlowHost {
    fn drop(&mut self) {
        if !self.goodbye() {
            tracing::warn!(
                wait_ms = GOODBYE_WAIT.as_millis(),
                "session flow: the goodbye did not finish before the exit"
            );
        }
    }
}

/// One update as the screens take it: the flow's, with the roster already
/// shared ([`Arc`]) so the shell can keep it across a rebuild of the screens.
#[derive(Debug)]
pub(crate) enum SessionUpdate {
    /// The server's roster.
    Roster(Arc<PregameCharacters>),
    /// Any other update, untouched (never [`FlowUpdate::Roster`]).
    Flow(FlowUpdate<WorldEvent>),
    /// The world map's load on the shell's worker, `0..=1`: the loading
    /// screen's bar.
    LoadProgress(f32),
    /// The creator instance's `StoC 380
    /// ChapterMask`, as the PvM chapter mask / `…Pvp` read it
    /// (`eden_ui::game::screens::CreationModel::chapter_masks`).
    ChapterMasks {
        /// The `PvE` mask (bit `1 << chapter`).
        pvm: u8,
        /// The `PvP` mask.
        pvp: u8,
    },
}

impl SessionUpdate {
    /// `update`, its roster moved into an [`Arc`].
    pub(crate) fn from_flow(update: FlowUpdate<WorldEvent>) -> Self {
        match update {
            FlowUpdate::Roster(roster) => Self::Roster(Arc::new(*roster)),
            other => Self::Flow(other),
        }
    }
}

/// The updates a shell hands the screens it hosts, in order.
pub(crate) type SessionInbox = Rc<RefCell<VecDeque<SessionUpdate>>>;

/// [`PlayedCard`], written by the screens and kept by the shell across the
/// screens' rebuild.
pub(crate) type PlayedSlot = Rc<RefCell<Option<PlayedCard>>>;

/// The `-character` launch value, until the session's first character
/// select takes it (GWToolbox `LoginModule.cpp` 45–51: honoured on the first
/// visit only). Its name is only compared, never read.
pub(crate) type LaunchSlot = Rc<RefCell<Option<eden_client::CharacterName>>>;

/// A reroll in flight (GWToolbox `RerollWindow.cpp` `Update`),
/// across the world, the screens and the next world: the world's Reroll
/// window sets it and leaves for character select; the screens select
/// [`Self::to`] by name and play it at once ([`Self::played`]); the shell
/// hands [`Self::plan`] to the played character's first world, which sends
/// its follow-ups (`eden_client::qol::reroll::WorldSteps`). Nothing is sent
/// for a reroll without it.
#[derive(Debug)]
pub(crate) struct RerollRequest {
    /// The character to play: its card in the roster the window listed
    /// (its name is only compared).
    pub(crate) to: PlayedCard,
    /// The follow-ups for its first world.
    pub(crate) plan: eden_client::qol::reroll::Plan,
    /// The screens played it; the next world takes the plan.
    pub(crate) played: bool,
}

impl RerollRequest {
    /// The window's click on card `slot` of the last Play's roster; `None`
    /// for the playing card (`Reroll` refuses it) or one the roster lacks.
    pub(crate) fn new(
        played: Option<&PlayedCard>,
        slot: usize,
        plan: eden_client::qol::reroll::Plan,
    ) -> Option<Self> {
        let played = played?;
        if slot == played.index || slot >= played.roster.characters().len() {
            return None;
        }
        Some(Self {
            to: PlayedCard {
                roster: Arc::clone(&played.roster),
                index: slot,
            },
            plan,
            played: false,
        })
    }

    /// `RerollFailed(failure)` at the screens:
    /// with `return_on_fail` (the plan's [`Plan::revert`]) the reroll back
    /// to the first character (`reverting_reroll`: none from it).
    ///
    /// [`Plan::revert`]: eden_client::qol::reroll::Plan::revert
    pub(crate) fn reverted(&self, failure: eden_client::qol::reroll::Failure) -> Option<Self> {
        let index = self.plan.revert?;
        Some(Self {
            to: PlayedCard {
                roster: Arc::clone(&self.to.roster),
                index,
            },
            plan: eden_client::qol::reroll::Plan::reverting(failure),
            played: false,
        })
    }
}

/// [`RerollRequest`], shared by the shell with every [`SessionLink`].
pub(crate) type RerollSlot = Rc<RefCell<Option<RerollRequest>>>;

/// The player's status across the screens and the worlds.
#[derive(Debug, Default)]
pub(crate) struct OnlineStatus {
    /// The status the screens' last Play sent (`CtoA 14`), until its first
    /// world takes it (the friend table's own status).
    pub(crate) sent: Option<u8>,
    /// GWToolbox's `last_online_status` (each map load's).
    pub(crate) memory: eden_client::qol::social::StatusMemory,
}

/// [`OnlineStatus`], shared by the shell with every [`SessionLink`].
pub(crate) type StatusSlot = Rc<RefCell<OnlineStatus>>;

/// A world shown: the reroll's plan when the screens played its character
/// (taken: once); a request not yet played stays, nothing else is armed.
pub(crate) fn take_played_reroll(slot: &RerollSlot) -> Option<eden_client::qol::reroll::Plan> {
    let mut pending = slot.borrow_mut();
    if !pending.as_ref().is_some_and(|r| r.played) {
        return None;
    }
    pending.take().map(|r| r.plan)
}

/// Where rebuilt screens stand: the session's roster and stage, as the shell
/// kept them while the world had the window.
#[derive(Debug)]
pub(crate) struct SessionResume {
    /// The last roster the server sent, if any.
    pub(crate) roster: Option<Arc<PregameCharacters>>,
    /// The flow's stage now.
    pub(crate) stage: FlowStage,
    /// The login's account prefs blob (`AtoC 22`), if any: the rebuilt
    /// screens' Options model imports it again (`crate::options`).
    pub(crate) account_prefs: Option<eden_client::session::flow::AccountPrefs>,
    /// The character played before the world, if the screens played one.
    pub(crate) played: Option<PlayedCard>,
}

/// The screens' end of a session flow the shell owns ([`crate::shell`]): the
/// commands they send and the updates the shell put in their inbox.
#[derive(Debug)]
pub(crate) struct SessionLink {
    /// The flow's command channel.
    pub(crate) commands: Sender<FlowCommand>,
    /// What the shell forwarded.
    pub(crate) inbox: SessionInbox,
    /// Where the screens record a Play for the shell ([`PlayedCard`]).
    pub(crate) played: PlayedSlot,
    /// `-character` ([`LaunchSlot`]).
    pub(crate) launch: LaunchSlot,
    /// A reroll in flight ([`RerollSlot`]).
    pub(crate) reroll: RerollSlot,
    /// The player's status ([`StatusSlot`]).
    pub(crate) status: StatusSlot,
}

impl SessionLink {
    /// Queues a command. A flow that is gone drops it.
    pub(crate) fn send(&self, command: FlowCommand) {
        let _ = self.commands.send(command);
    }

    /// Every update since the last call.
    pub(crate) fn drain(&self) -> Vec<SessionUpdate> {
        self.inbox.borrow_mut().drain(..).collect()
    }
}

/// The worker's flow panicked (the panic hook has logged
/// it): the screens go back to the login screen with
/// [`FlowFailure::WorkerPanicked`], and the watchdog stops counting a stall.
/// `recovered`: the flow was signed out and takes the next Log In.
fn worker_panicked(outbox: &Sender<FlowUpdate<WorldEvent>>, recovered: bool) {
    crate::frame_watch::flow_idle();
    if recovered {
        crate::report(&format_args!(
            "session-flow worker: the flow panicked; back to the login screen, Log In again"
        ));
    } else {
        crate::report(&format_args!(
            "session-flow worker: the flow panicked twice; restart Eden to log in"
        ));
    }
    let _ = outbox.send(FlowUpdate::Stage(FlowStage::Login {
        failure: Some(FlowFailure::WorkerPanicked),
    }));
}

/// The worker: commands in, [`step`], updates out, until the window's end of
/// the channel is gone (then the goodbye).
/// A worker command this slow is reported with its name.
const SLOW_COMMAND: Duration = Duration::from_secs(1);

fn work<P, A, G, C>(
    flow: &mut Flow<P, A, G, C>,
    world: &mut WorldFeed,
    inbox: &Receiver<FlowCommand>,
    outbox: &Sender<FlowUpdate<WorldEvent>>,
) where
    P: PortalSignIn,
    A: AuthTransport,
    G: GameTransport<World = WorldEvent>,
    C: Clock,
{
    let mut repeat = None;
    loop {
        let mut next = inbox.recv_timeout(PUMP_INTERVAL);
        // Every command queued meanwhile (a Cancel pressed during a slow sign-in) is carried
        // out before the links are pumped: an answer that arrives after a Cancel is never
        // taken.
        loop {
            if !apply_next(flow, next, &mut repeat, outbox) {
                return;
            }
            next = match inbox.try_recv() {
                Ok(command) => Ok(command),
                Err(_) => break,
            };
        }
        crate::frame_watch::flow_busy("flow: pump (the account and game links)");
        let updates = step(flow, world, Instant::now());
        let again = repeat.take().map(FlowUpdate::Stage);
        for update in updates.into_iter().chain(again) {
            if outbox.send(update).is_err() {
                flow.sign_out();
                return;
            }
        }
        crate::frame_watch::flow_idle();
    }
}

/// One turn of the worker's channel: a command carried out (`true`), or the end (`false`:
/// Exit or the window gone, after the goodbye).
fn apply_next<P, A, G, C>(
    flow: &mut Flow<P, A, G, C>,
    next: Result<FlowCommand, RecvTimeoutError>,
    repeat: &mut Option<FlowStage>,
    outbox: &Sender<FlowUpdate<WorldEvent>>,
) -> bool
where
    P: PortalSignIn,
    A: AuthTransport,
    G: GameTransport<World = WorldEvent>,
    C: Clock,
{
    match next {
        Ok(FlowCommand::Exit) | Err(RecvTimeoutError::Disconnected) => {
            flow.sign_out();
            // Read by whoever still holds the host (`FlowHost::goodbye`).
            for update in flow.take_updates() {
                let _ = outbox.send(update);
            }
            return false;
        }
        Ok(FlowCommand::AccountSiteLink { request, delete }) => {
            ask_site_link(flow.site_link_job(delete), request, outbox);
        }
        Ok(command) => {
            // The watchdog's beat (`frame_watch`); a slow
            // command names its stage after the fact, never its content.
            let what = command.stage();
            crate::frame_watch::flow_busy(what);
            let sign_in = matches!(command, FlowCommand::SignIn(..));
            let before = flow.stage();
            let started = Instant::now();
            apply(flow, command);
            if let Some(stage) = repeated_refusal(sign_in, before, flow.stage()) {
                *repeat = Some(stage);
            }
            let took = started.elapsed();
            if took >= SLOW_COMMAND {
                crate::report(&format_args!(
                    "session-flow worker: {what} took {} ms",
                    took.as_millis()
                ));
            }
        }
        Err(RecvTimeoutError::Timeout) => {}
    }
    true
}

/// Runs Edit Account's site-link `job` on a thread of its own and sends its
/// answer, numbered `request`, to the screens: the portal may take its whole
/// operation budget (`eden_portal::flow::OPERATION_BUDGET`, 60 s), and the
/// flow's thread must keep pumping the account link meanwhile. A thread that
/// will not start answers at once with the failure of a request never sent.
fn ask_site_link(
    job: eden_client::session::flow::SiteLinkJob,
    request: u32,
    outbox: &Sender<FlowUpdate<WorldEvent>>,
) {
    let out = outbox.clone();
    let spawned = std::thread::Builder::new()
        .name("eden-site-link".to_owned())
        .spawn(move || {
            let link = job();
            let _ = out.send(FlowUpdate::AccountSiteLink { request, link });
        });
    if spawned.is_err() {
        let link = Err(
            eden_client::session::flow::PortalError::OperationOutOfOrder {
                what: "an account-site link whose thread did not start",
            },
        );
        let _ = outbox.send(FlowUpdate::AccountSiteLink { request, link });
    }
}

/// A sign-in refused for the same reason as the last leaves the stage as it
/// was, and the flow reports only a change (`Flow::set_stage`), so the
/// screens would hear nothing and show no error box: the stage again, for
/// the screens to say so.
fn repeated_refusal(sign_in: bool, before: FlowStage, after: FlowStage) -> Option<FlowStage> {
    (sign_in && before == after && matches!(after, FlowStage::Login { failure: Some(_) }))
        .then_some(after)
}

/// The viewer's movement orders for the link: taken every pass, and sent only
/// in the world. Orders given outside it were for an instance already left
/// (or not yet joined): its coordinates mean nothing in the next one.
pub(crate) fn moves_for_link(
    in_world: bool,
    world: &WorldFeed,
) -> Vec<eden_client::session::flow::MoveCommand> {
    let moves = world.take_moves();
    if in_world { moves } else { Vec::new() }
}

/// One worker pass at `now`: pump the links, build the drawn world from the
/// game link's messages (a map load starts a fresh one), advance it one
/// frame, and send its stall notice on the game link. Returns what the
/// screens get — everything but the world messages, which stay here.
pub(crate) fn step<P, A, G, C>(
    flow: &mut Flow<P, A, G, C>,
    world: &mut WorldFeed,
    now: Instant,
) -> Vec<FlowUpdate<WorldEvent>>
where
    P: PortalSignIn,
    A: AuthTransport,
    G: GameTransport<World = WorldEvent>,
    C: Clock,
{
    flow.pump(Duration::ZERO);
    crate::frame_watch::flow_busy("flow: the world's updates");
    let mut out = Vec::new();
    for update in flow.take_updates() {
        match update {
            FlowUpdate::World(event) => world.apply(event),
            FlowUpdate::Stage(FlowStage::InWorld(entry)) => {
                world.enter_map(entry);
                out.push(FlowUpdate::Stage(FlowStage::InWorld(entry)));
            }
            other => out.push(other),
        }
    }
    // The controlled agent's walk and clicks (`agent_view`'s session player):
    // the world model's orders, on the link in the order given.
    crate::frame_watch::flow_busy("flow: movement orders and the stall notice");
    for command in moves_for_link(matches!(flow.stage(), FlowStage::InWorld(_)), world) {
        if let Err(error) = flow.send_move(command) {
            tracing::debug!(%error, "session flow: a movement order was refused");
        }
    }
    if matches!(flow.stage(), FlowStage::InWorld(_))
        && let Some(notice) = world.frame(now)
    {
        if let Err(error) = flow.send_stall_notice(notice) {
            tracing::info!(%error, "session flow: a stall notice was refused");
        }
        // A failed send is a lost link and took the flow out of the world: say so.
        out.extend(flow.take_updates());
    }
    out
}

#[allow(clippy::too_many_lines, reason = "one arm per flow command")]
fn apply<P, A, G, C>(flow: &mut Flow<P, A, G, C>, command: FlowCommand)
where
    P: PortalSignIn,
    A: AuthTransport,
    G: GameTransport,
    C: Clock,
{
    let refused = match command {
        FlowCommand::SignIn(login, password) => flow.sign_in(login, password),
        FlowCommand::Code(code, remember) => flow.submit_second_factor(code, remember),
        FlowCommand::Rename { slot, name, paid } => flow.rename(slot, &name, paid),
        FlowCommand::CancelCode => {
            flow.cancel();
            Ok(())
        }
        FlowCommand::AcceptEula => {
            flow.accept_eula();
            Ok(())
        }
        FlowCommand::EmailContinue => {
            flow.email_continue();
            Ok(())
        }
        FlowCommand::EmailResend => {
            flow.email_resend();
            Ok(())
        }
        FlowCommand::EmailLogout => {
            flow.email_logout();
            Ok(())
        }
        FlowCommand::DeclineEula => {
            flow.decline_eula();
            Ok(())
        }
        FlowCommand::ReconnectAnswer(yes) => flow.answer_reconnect(yes),
        FlowCommand::ChooseAccount(index) => flow.choose_account(index),
        FlowCommand::Play(slot) => flow.play(slot),
        FlowCommand::PlayWith {
            slot,
            status,
            district,
        } => {
            flow.set_district_prefs(district);
            flow.play_with_status(slot, status)
        }
        FlowCommand::Delete(slot) => flow.delete(slot),
        // The key zeroed after the check, as Edit Account's.
        FlowCommand::CheckAccessKey(mut key) => {
            let sent = flow.check_access_key(&key);
            eden_core::wipe(&mut key);
            sent
        }
        FlowCommand::EndAccessKeyCheck => {
            flow.end_access_key_check();
            Ok(())
        }
        // One send each, never retried; the key zeroed after it.
        FlowCommand::EditKeyCheck(mut key) => {
            let sent = flow.check_key(&key);
            eden_core::wipe(&mut key);
            sent
        }
        FlowCommand::EditKeyAdd { mut key, force } => {
            let sent = flow.add_key(&key, force);
            eden_core::wipe(&mut key);
            sent
        }
        // Carried out by `apply_next` (`ask_site_link`), never here.
        FlowCommand::AccountSiteLink { .. } => Ok(()),
        FlowCommand::CreateBegin { pvp } => flow.begin_create(pvp),
        FlowCommand::CreatePreview {
            appearance,
            chapter,
            dye,
        } => flow.send_creation_preview(appearance, chapter, dye),
        FlowCommand::Create { name, card, flags } => flow.create(&name, &card, flags),
        FlowCommand::CreateCancel => {
            flow.cancel_create();
            Ok(())
        }
        FlowCommand::CharSelectShown => {
            flow.char_select_shown();
            Ok(())
        }
        FlowCommand::LeaveWorld => flow.leave_world(),
        FlowCommand::Chat { agent, text } => flow.send_chat(agent, &text),
        FlowCommand::Party(command) => flow.send_party(command),
        FlowCommand::Skill(command) => flow.send_skill(command),
        FlowCommand::Item(command) => flow.send_item(command),
        FlowCommand::CinematicSkip => flow.send_cinematic_abort(),
        FlowCommand::PlayerStatus(status) => flow.set_player_status(status),
        FlowCommand::Language(language) => {
            flow.set_language(language);
            Ok(())
        }
        FlowCommand::Friend(send) => flow.send_friend(&send),
        FlowCommand::RedirectMission(to) => flow.redirect_mission(to),
        FlowCommand::RedirectGuildHall(guild) => flow.redirect_guild_hall(guild),
        FlowCommand::QueryInstanceCount {
            mission,
            territory,
            game_type,
        } => flow.query_instance_count(mission, territory, game_type),
        FlowCommand::SavePrefs(change) => {
            flow.save_prefs(*change.prefs, change.account, change.character);
            Ok(())
        }
        FlowCommand::SaveWindows(windows) => {
            flow.save_account_windows(windows);
            Ok(())
        }
        // `work` ends the worker on `Exit`; here it is a Log Out.
        FlowCommand::SignOut | FlowCommand::Exit => {
            flow.sign_out();
            Ok(())
        }
    };
    if let Err(error) = refused {
        tracing::warn!(%error, "session flow: a screen's command was refused");
    }
}

/// The mock account's characters: `roster`'s looks under invented names.
fn mock_roster(roster: &PregameCharacters) -> Vec<MockCharacter> {
    roster
        .characters()
        .iter()
        .enumerate()
        .map(|(i, card)| {
            MockCharacter::from_card(&format!("Eden Mock {}", i.saturating_add(1)), card)
        })
        .collect()
}

/// `EDEN_FLOW_MAP`, or the default map.
pub(crate) fn mock_map() -> MapEntry {
    std::env::var(FLOW_MAP_ENV)
        .ok()
        .and_then(|text| parse_map(&text))
        .unwrap_or(DEFAULT_MAP)
}

/// `<file id>,<x>,<y>[,<plane>]`.
fn parse_map(text: &str) -> Option<MapEntry> {
    let mut parts = text.split(',').map(str::trim);
    let map_file_id = parts.next()?.parse().ok()?;
    let x: f32 = parts.next()?.parse().ok()?;
    let y: f32 = parts.next()?.parse().ok()?;
    let plane = match parts.next() {
        Some(plane) => plane.parse().ok()?,
        None => 0,
    };
    if parts.next().is_some() || !x.is_finite() || !y.is_finite() {
        return None;
    }
    Some(MapEntry {
        map_file_id,
        spawn: [x, y],
        plane,
    })
}

pub(crate) fn report(line: &std::fmt::Arguments<'_>) {
    // Through the crate's report, so a run with no console keeps the line in its log.
    crate::report(&format_args!("session flow: {line}"));
}

#[cfg(test)]
mod tests;
