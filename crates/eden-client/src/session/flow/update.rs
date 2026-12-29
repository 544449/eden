//! What the flow tells its screens: the stage, the failures and refusals, and
//! the updates with their payloads.

use super::{
    AccountAlias, AccountLinkUrl, AuthType, Classify, DeleteOutcome, Endpoint, GameIoError,
    InstanceAsk, LinkIoError, MapEntry, PortalError, PrefsBlob, PregameCharacters,
};

/// Where the flow is, as the screens need it.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum FlowStage {
    /// The login screen. `failure`: why the last attempt ended, if it did.
    Login {
        /// The last attempt's end.
        failure: Option<FlowFailure>,
    },
    /// The portal asked for a one-time code (`EDEN-3204`).
    SecondFactor {
        /// Which method; selects the prompt text.
        method: AuthType,
    },
    /// The portal found more than one game account (`EDEN-3208`).
    ChooseAccount {
        /// How many.
        count: u32,
    },
    /// Leg B: the auth link is connecting, keying and logging in.
    Connecting,
    /// The login succeeded and the account must accept
    /// this EULA first (`Flow::accept_eula`, `Flow::decline_eula`).
    Eula(crate::eula::Eula),
    /// The login succeeded with the
    /// account's e-mail rejected or returned (`AtoC 20` 2 / 3): the
    /// `ValidationError` dialog (`Flow::email_continue`,
    /// `Flow::email_resend`, `Flow::email_logout`).
    EmailValidation,
    /// Character select: `Flow::roster` is the server's roster.
    CharSelect,
    /// A delete is on the wire.
    Deleting,
    /// Play: select, instance request, redirect, game connect, until the map.
    Joining,
    /// `StoC 405` arrived: load this map and stand here.
    InWorld(MapEntry),
    /// `Flow::leave_world`: `CtoS 8` is out; character select follows the
    /// game server's close, or `GAME_LEAVE_WAIT`.
    LeavingWorld,
    /// `Flow::begin_create`: `CtoA 41` for the creation instance is out,
    /// then its game link connects and streams the creation data, until
    /// `394`.
    CreateJoining,
    /// `394 CreationDataEnd` arrived and `CtoS 138` went out: the create
    /// screen is live; `Flow::create` sends `CtoS 139`.
    Creating,
}

/// Why the flow went back to the login screen. Kinds and numbers only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum FlowFailure {
    /// The portal refused or failed; its `EDEN-*` code is
    /// `eden_core::Classify::code`.
    #[error(transparent)]
    Portal(PortalError),
    /// A live link configuration could not be assembled.
    #[error("the account link cannot be configured (a live link still lacks inputs)")]
    LinkConfig,
    /// The auth server refused the login (`AtoC 3`).
    #[error("the account login was refused with net error {error}")]
    LoginRefused {
        /// The net-error code.
        error: u32,
    },
    /// `AtoC 27 BlockInfoError` refused the login: the account is blocked
    /// (`SessionError::LoginBlocked`).
    #[error("the account login was refused with net error {error} (blocked)")]
    LoginBlocked {
        /// The net-error code.
        error: u32,
        /// The block's `u32`.
        value: u32,
        /// The GM block reason.
        reason: u32,
    },
    /// The auth server refused the character selection.
    #[error("the character selection was refused with net error {error}")]
    SelectRefused {
        /// The net-error code.
        error: u32,
    },
    /// The auth link closed.
    #[error("the account link ended")]
    AuthDisconnected,
    /// The auth link's transport failed.
    #[error(transparent)]
    AuthIo(LinkIoError),
    /// The auth link broke protocol (a `SessionError` other than a refusal).
    #[error("the account link broke protocol")]
    AuthProtocol,
    /// The game link closed.
    #[error("the game server closed the connection")]
    GameDisconnected,
    /// The game link's transport failed.
    #[error(transparent)]
    GameIo(GameIoError),
    /// `AtoC 9` arrived without the two GUIDs the game connect needs.
    #[error("the game server's handoff is incomplete")]
    HandoffIncomplete,
    /// The thread running the flow panicked (a defect; the
    /// log has the panic). The worker signs the flow out and takes the next
    /// sign-in; a second panic during that reset ends it.
    #[error("the session flow stopped on a defect (the log has its panic)")]
    WorkerPanicked,
}

impl FlowFailure {
    /// The `EDEN-*` code where the failure has one (the portal's).
    #[must_use]
    pub fn code(&self) -> Option<&'static str> {
        match self {
            Self::Portal(error) => Some(error.code()),
            _ => None,
        }
    }

    /// The portal's `<Error code>` where the failure carries one: the
    /// number the client's UI shows as a net error (the
    /// attribute overwrites `ErrInfo.code`). A number, never text.
    #[must_use]
    pub fn server_code(&self) -> Option<u16> {
        match self {
            Self::Portal(
                PortalError::Refused { info, .. }
                | PortalError::RefusedDistinguished { info, .. }
                | PortalError::UnrecognisedServerCode { info, .. }
                | PortalError::NoGameAccountWithServerError { info }
                | PortalError::SecondFactorRejected { info: Some(info) }
                | PortalError::RateLimited {
                    info: Some(info), ..
                },
            ) => Some(info.code),
            _ => None,
        }
    }

    /// The portal refused the second factor's request
    /// (`upgrade_login.xml`). The client passes that refusal's server code
    /// through as it is; only the password's step remaps 42 to 242.
    #[must_use]
    pub fn on_second_factor(&self) -> bool {
        matches!(
            self,
            Self::Portal(
                PortalError::SecondFactorRejected { .. }
                    | PortalError::RefusedDistinguished {
                        endpoint: Endpoint::LoginUpgrade,
                        ..
                    }
            )
        )
    }
}

/// The request a refused Play's or creation's `AtoC 3` closed ([`FlowUpdate::PlayRefused`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayRefusal {
    /// The character select (`CtoA 10`).
    Select,
    /// The instance request (`CtoA 41`, or 37 for a guild hall).
    Instance(InstanceAsk),
}

/// Why a `Flow` call was refused. Nothing changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum FlowError {
    /// The call does not fit the current stage.
    #[error("the flow is not at a stage that admits {what}")]
    OutOfOrder {
        /// What was attempted. A fixed string.
        what: &'static str,
    },
    /// A roster index past the list.
    #[error("character index {index} is past the {count} characters")]
    NoSuchCharacter {
        /// The index asked for.
        index: usize,
        /// The roster's length.
        count: usize,
    },
    /// The card's map is past the game program's zone table
    /// (`SessionError::MapPastZoneTable`): nothing was sent.
    #[error("map {map_id} is past the game program's zone table")]
    MapPastZoneTable {
        /// The map.
        map_id: u32,
    },
}

/// What the flow tells its screens, in order.
#[derive(Debug)]
#[non_exhaustive]
pub enum FlowUpdate<W> {
    /// The stage changed.
    Stage(FlowStage),
    /// The roster changed (login, delete): a snapshot, the screens' own.
    Roster(Box<PregameCharacters>),
    /// Right after each [`Self::Roster`]: the account's current character
    /// as a slot of it, `None` when no card is it. The server's current
    /// character is the login's `AtoC 17 AccountInfo +0x30` (a re-select's
    /// `AtoC 17` replaces it), matched to the `AtoC 7`
    /// record with that `Guid`; the client selects it by name on a fresh build. A
    /// slot, never the `Guid`.
    CurrentCharacter(Option<usize>),
    /// The server refused a Play (its select's or instance request's
    /// `AtoC 3`) or a creation's instance request: the flow is back at [`FlowStage::CharSelect`], sent just
    /// before this; the screens show `error`.
    PlayRefused {
        /// The net-error code.
        error: u32,
        /// Which request was refused (the box's text depends on it).
        refused: PlayRefusal,
    },
    /// The server refused an in-game redirect (its `AtoC 3`): the world stays
    /// and shows `error`.
    RedirectRefused {
        /// The net-error code.
        error: u32,
        /// What it asked for.
        ask: InstanceAsk,
    },
    /// A Play from character select was refused before anything was sent
    /// (`Flow::play`'s error): the flow stays at [`FlowStage::CharSelect`];
    /// the screens leave the loading screen, with no box.
    PlayNotSent,
    /// A delete ended.
    Deleted(DeleteOutcome),
    /// A rename ended (`Flow::rename`); a
    /// success is followed by the renamed roster.
    Renamed(super::super::RenameOutcome),
    /// The resend was refused (a net error);
    /// the client's net error `(5, 0x11, …)`. A success goes on
    /// (`Flow::email_continue`).
    EmailResendRefused {
        /// The net-error code.
        error: u32,
    },
    /// The account-create screen's key check
    /// answered (`Flow::check_access_key`).
    AccessKey(super::super::access_key::AccessKeyOutcome),
    /// Edit Account's Add Key answered (`Flow::add_key`), or the link
    /// lost while it was out ([`AddKeyOutcome::Unknown`](super::super::access_key::AddKeyOutcome)).
    KeyAdded(super::super::access_key::AddKeyOutcome),
    /// Edit Account's key check (`add` false) or add was refused before it
    /// went out (`Flow::check_key`, `Flow::add_key`): nothing was sent.
    KeyNotSent {
        /// The add, not the check.
        add: bool,
    },
    /// Edit Account's site link answered (`Flow::site_link_job`, run by
    /// the caller on a thread of its own): the link for the OS browser, a
    /// sign-in credential (redacted in `Debug`, never logged, shown or
    /// kept), or the portal's failure.
    AccountSiteLink {
        /// The screens' number for the request it answers.
        request: u32,
        /// The link, or why there is none.
        link: Result<AccountLinkUrl, PortalError>,
    },
    /// A world message from the game link, untouched.
    World(W),
    /// The game server is about to be joined: the loading screen's cue
    /// (the client posts `kMapChange` here, before the connection exists).
    GameJoin(GameJoin),
    /// The login completed for this account (`AtoC 7`'s `Guid`): sent
    /// before [`Self::AccountPrefs`]. Eden keys per-account local files by a
    /// digest of it (the chat on disk); never logged.
    Account(AccountId),
    /// The login completed with the account's preference blob (`AtoC 22`). Sent
    /// before the login's [`Self::Roster`].
    AccountPrefs(AccountPrefs),
    /// The playing character's preference blob (`StoC 181`), with the
    /// character's key (`options::save::character_key`): the Options model
    /// takes it as that character's.
    CharPrefs {
        /// The character's key (`options::save::character_key`: a digest of
        /// its `Guid`, never the `Guid`).
        character: String,
        /// The blob.
        blob: PrefsBlob,
    },
    /// The login found a kept reconnect record for
    /// the account's current character: the screens open the reconnect prompt
    /// (text `0xb8f0`, untimed) and answer with `Flow::answer_reconnect`.
    ReconnectOffer,
    /// The game link was lost in the world
    /// with a kept record (net error 5 / `0xbb`): the flow is back at character
    /// select on the same account link and the screens open the **timed**
    /// prompt (`0xb8ef`), answered with `Flow::answer_reconnect`.
    ReconnectOfferTimed,
    /// The game link was lost in an outpost, which leaves nothing to
    /// reconnect to: the flow is back at character select on the same
    /// account link, and the screens show the lost connection's error box
    /// (net error 7). The next Play is an ordinary one.
    GameLinkLost,
    /// A create refused: the server's `StoC 395` code, or Eden's own
    /// refusal (`CREATE_NOT_BUILT`). The screen re-enables and shows the
    /// error dialog for `code` (the character-create error box).
    CreateRefused {
        /// The net error shown.
        code: u32,
    },
    /// The account link's friend feed (`AtoC 10`/`11`/`32`,
    /// `crate::friends`), in arrival order.
    Friends(Vec<crate::friends::FriendEvent>),
    /// The district counts `AtoC 26` answered (`Flow::query_instance_count`,
    /// `crate::maps::world_map::district::counts`), in arrival order.
    DistrictCounts(Vec<crate::maps::world_map::district::counts::CountReport>),
    /// `AtoC 12` whispers (`crate::friends::whisper`), in arrival order; the
    /// caller filters them (pref `0x55`) and queues their lines.
    Whispers(Vec<crate::friends::whisper::IncomingWhisper>),
    /// `AtoC 13` system texts (`crate::chat::system_text`), in arrival
    /// order; the caller turns them into chat lines.
    SystemTexts(Vec<crate::chat::system_text::SystemText>),
    /// The game accounts [`FlowStage::ChooseAccount`] offers, in
    /// the portal's order (what `Flow::choose_account` counts), sent just
    /// before that stage. Redacted in `Debug`; for the chooser's rows only
    /// (`crate::choose_account`).
    GameAccounts(Vec<AccountAlias>),
    /// A `CtoA 53`'s `AtoC 38 ShopPromotionBits`, bit 0: character
    /// select's `Purchase` button.
    StorePromotion(bool),
    /// An `AtoC 23` stream ended: fileId 10's new
    /// contents, or its removal (`super::super::motd`); the driver keeps it and
    /// sends its CRC at the next login (`LinkConfig::motd_crc`).
    Motd(super::super::motd::MotdFile),
}

/// `AtoC 22`'s preference blob, for `crate::prefs`; an Options change goes
/// back through `Flow::save_account_prefs`.
/// Its `Debug` prints the length (the blob holds the account's `SlotOrder`
/// string and login-method values).
#[derive(Clone, PartialEq, Eq)]
pub struct AccountPrefs(pub Vec<u8>);

/// An account's `Guid` bytes ([`FlowUpdate::Account`]). Its `Debug` prints
/// nothing of them.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct AccountId(pub [u8; 16]);

impl std::fmt::Debug for AccountId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AccountId(..)")
    }
}

impl std::fmt::Debug for AccountPrefs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "AccountPrefs({} bytes)", self.0.len())
    }
}

/// What the loading screen takes from `AtoC 9` at the join.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct GameJoin {
    /// The destination map (`EMission`).
    pub map_id: u32,
    /// A game redirect's mission map id; `None` for the account join, whose
    /// instance type the client derives from the zone's type
    /// (`crate::instance::join_map`).
    pub mission_map: Option<u32>,
    /// The game server's IPv4 address, `None` for a family other than
    /// `AF_INET`. **Drawn on screen only**; never logged.
    pub server: Option<[u8; 4]>,
    /// The instance's territory: a game redirect's
    /// (the redirect's sign-extended `words[1]`; `None` for its `−3`, kept), or
    /// the account join's, its request's (`Session::current_territory`).
    pub territory: Option<i32>,
    /// The played card's `PvP` bit (`Session::current_is_pvp`). **Not**
    /// the player's prebuilt flag, which reads the player's own `89`
    /// `ClassPlayer` row (the world UI takes it from
    /// `SessionWorld::controlled_prebuilt`); nothing gates on this field.
    pub prebuilt: bool,
}

impl std::fmt::Debug for GameJoin {
    /// The map only: the address is the handoff's.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GameJoin")
            .field("map_id", &self.map_id)
            .finish_non_exhaustive()
    }
}
