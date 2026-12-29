//! The three seams [`Flow`](super::Flow) drives: the portal, the auth link's
//! bytes, and the game link's decoded messages.
//!
//! **Why each seam sits where it does.** This crate may not name
//! `eden-network` or `eden-link`, so every trait here is written
//! in this crate's vocabulary: `eden-portal`'s types for Leg A, bytes for the
//! auth link (the [`Session`](crate::Session) machine is the whole client side
//! of that protocol, so a transport there moves bytes and nothing else), and
//! already-decoded messages for the game link (the decoder is `eden-network`'s).
//! The real implementations are adapters in the composition root; the mocks
//! are [`super::mock`].
//!
//! **Credentials cross by reference and are never kept**: [`PortalSignIn`]
//! borrows the login name, the password and the one-time code for one call.

use std::net::{Ipv4Addr, SocketAddrV4};
use std::time::Duration;

use eden_account::msg::NetAddress;
use eden_account::msg::atoc::RedirectClientResponse;
use eden_core::{OtpCode, Password};
use eden_portal::{AccountAlias, AccountLinkUrl, LoginName, PortalError, Progress};

use crate::session::play::GameHandoff;
use crate::world::StallNotice;

/// Leg A: the portal's three human-facing steps, as
/// `eden_portal::PortalClient` has them. The flow passes no creation flags
/// and never allow-lists an IP.
pub trait PortalSignIn: Send {
    /// Session create + login (`PortalClient::sign_in`).
    ///
    /// # Errors
    ///
    /// The portal's own.
    fn sign_in(&mut self, login: &LoginName, password: &Password) -> Result<Progress, PortalError>;

    /// The one-time code (`PortalClient::submit_second_factor`). A rejected
    /// code is `PortalError::SecondFactorRejected` and leaves the portal at
    /// the same prompt; the flow ends the attempt on it, as the client does
    /// (`Flow::submit_second_factor`). `allowlist_ip` is the
    /// dialog's "Remember this network" (`crate::second_factor`).
    ///
    /// # Errors
    ///
    /// The portal's own.
    fn submit_second_factor(
        &mut self,
        otp: &OtpCode,
        allowlist_ip: bool,
    ) -> Result<Progress, PortalError>;

    /// The chosen game account (`PortalClient::choose_account`).
    ///
    /// # Errors
    ///
    /// The portal's own.
    fn choose_account(&mut self, index: usize) -> Result<Progress, PortalError>;

    /// The aliases a `Blocked::ChooseGameAccount` offers, in the
    /// portal's order (what [`Self::choose_account`] counts); empty with no
    /// choice outstanding (`PortalClient::account_choices`). For the chooser
    /// dialog's rows only.
    fn account_choices(&self) -> Vec<AccountAlias>;

    /// The account-site link's request (`PortalClient::account_site_link`,
    /// endpoint #6) on the signed-in session, to run on a thread of its own:
    /// it may take the portal's whole operation budget, and the flow's thread
    /// keeps the account link alive. `None` with no session. The link is a
    /// sign-in credential: never logged.
    fn site_link_job(&self) -> Option<SiteLinkJob>;
}

/// One account-site link request, detached from the portal client that made
/// it ([`PortalSignIn::site_link_job`]).
pub type SiteLinkJob = Box<dyn FnOnce() -> Result<AccountLinkUrl, PortalError> + Send>;

/// The portal client itself, on its live transport. Nothing in this crate
/// constructs one: `eden_portal::bootstrap` does, in the composition root,
/// and only `main` runs a live link.
impl PortalSignIn for eden_portal::LivePortalClient {
    fn sign_in(&mut self, login: &LoginName, password: &Password) -> Result<Progress, PortalError> {
        Self::sign_in(self, login, password, eden_portal::CreationFlags::default())
    }

    fn submit_second_factor(
        &mut self,
        otp: &OtpCode,
        allowlist_ip: bool,
    ) -> Result<Progress, PortalError> {
        Self::submit_second_factor(self, otp, allowlist_ip)
    }

    fn choose_account(&mut self, index: usize) -> Result<Progress, PortalError> {
        Self::choose_account(self, index)
    }

    fn account_choices(&self) -> Vec<AccountAlias> {
        Self::account_choices(self)
            .iter()
            .map(|alias| AccountAlias::new(alias.as_str_for_chooser().to_owned()))
            .collect()
    }

    fn site_link_job(&self) -> Option<SiteLinkJob> {
        let mut client = self.site_link_client()?;
        Some(Box::new(move || client.account_site_link()))
    }
}

/// What one [`AuthTransport::receive`] found.
#[derive(Debug, PartialEq, Eq)]
pub enum Received {
    /// Bytes, in arrival order, any split.
    Bytes(Vec<u8>),
    /// Nothing within the wait.
    Nothing,
    /// The link is over: `None` the server's clean close, `Some` the kind of
    /// the read error that ended it.
    Closed(Option<std::io::ErrorKind>),
}

/// A transport failure, by kind only: no address, no bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum LinkIoError {
    /// The connection could not be opened.
    #[error("the connection could not be opened")]
    Connect,
    /// A send failed.
    #[error("a send failed")]
    Send,
    /// A receive failed.
    #[error("a receive failed")]
    Receive,
}

/// The auth link's socket, driven by the session's [`Directive`](crate::Directive)s.
///
/// The server address is the transport's: the
/// session carries none.
pub trait AuthTransport: Send {
    /// `Directive::Connect`. The flow feeds `SessionEvent::Connected` on `Ok`.
    ///
    /// # Errors
    ///
    /// [`LinkIoError::Connect`].
    fn connect(&mut self) -> Result<(), LinkIoError>;

    /// `Directive::Send`: already framed and, past keying, encrypted.
    ///
    /// # Errors
    ///
    /// [`LinkIoError::Send`].
    fn send(&mut self, bytes: &[u8]) -> Result<(), LinkIoError>;

    /// `Directive::DisableNagling`.
    fn disable_nagling(&mut self);

    /// Waits at most `wait` for bytes.
    ///
    /// # Errors
    ///
    /// [`LinkIoError::Receive`].
    fn receive(&mut self, wait: Duration) -> Result<Received, LinkIoError>;

    /// `Directive::Disconnect`. Idempotent.
    fn disconnect(&mut self);

    /// The offline demo's create, which no wire message carries (the live
    /// create is the creation instance's `CtoS 139`, [`GameTransport::send_create`]):
    /// a server that creates without one takes
    /// `name` wearing `card`'s look into its roster and returns the record's
    /// summary bytes (`AtoC 7`'s). Every real link refuses: `None`.
    fn create_offline(&mut self, name: &str, card: &crate::CharacterCard) -> Option<Vec<u8>> {
        let _ = (name, card);
        None
    }

    /// Whether this server creates without a wire message
    /// ([`Self::create_offline`]): the mock server only. A real link answers
    /// `false`, and the flow drives the live create sequence instead.
    fn creates_offline(&self) -> bool {
        false
    }
}

/// A preference blob off the game link (`StoC 181`). `Debug` prints its
/// length.
#[derive(Clone, PartialEq, Eq)]
pub struct PrefsBlob(pub Vec<u8>);

impl std::fmt::Debug for PrefsBlob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PrefsBlob({} bytes)", self.0.len())
    }
}

/// What the game link reports, already decoded.
#[derive(Debug, PartialEq)]
pub enum GameUpdate<W> {
    /// `StoC 405 LoadMap`: the map to load and where the player stands.
    MapLoad(MapEntry),
    /// A world message (agents, movement), passed through to the world view
    /// untouched.
    World(W),
    /// `StoC 421 Redirect`: the server hands this connection to another
    /// instance (every in-game map change).
    Redirect(GameRedirect),
    /// `StoC 401 ErrorRedirect {mission}`: the instance cannot be entered; the
    /// client travels itself to `mission` ([`super::Flow`]'s error redirect).
    ErrorRedirect {
        /// `EMission`.
        mission: u32,
    },
    /// `StoC 262 Undelivered`: the game server could not deliver the
    /// chat line in this slot of the sent ring.
    Undelivered {
        /// The ring index.
        ring_index: u32,
    },
    /// `StoC 181 Prefs`: the playing character's preference blob. Account data:
    /// never logged.
    CharPrefs {
        /// The joined character's key, computed by the link from this
        /// connection's handoff: a one-way digest of its `Guid`
        /// ([`crate::options::save::character_key`]), never the `Guid`.
        key: String,
        /// The blob.
        blob: PrefsBlob,
    },
    /// The game server closed the link.
    Closed,
    /// The creation instance's `394 CreationDataEnd` arrived and `CtoS 138`
    /// went out: the create screen opens.
    CreationReady,
    /// `395 CreationError`: the create screen re-enables and shows the
    /// client's text for `code` (the character-create error box).
    CreationRejected {
        /// The net-error code.
        code: u32,
    },
    /// `392 CreationComplete`: the character the server made.
    Created(CreatedOnServer),
}

/// `392 CreationComplete`'s fields the account link needs: `CtoA 10` takes the
/// server's spelling of the name, the roster takes the summary. The `Guid` stays on the game link.
/// The name is personal data: `Debug` prints the map and two lengths.
#[derive(Clone, PartialEq, Eq)]
pub struct CreatedOnServer {
    /// The name, UTF-16, at most 19 units.
    pub name: Vec<u16>,
    /// The map the character starts in.
    pub map_id: u16,
    /// The character summary, at most 64 bytes.
    pub summary: Vec<u8>,
}

impl std::fmt::Debug for CreatedOnServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CreatedOnServer")
            .field("map_id", &self.map_id)
            .field("name_units", &self.name.len())
            .field("summary_bytes", &self.summary.len())
            .finish()
    }
}

/// The creation preview a [`GameTransport`] sends as `CtoS 96` and seven
/// `CtoS 132`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CreationPreview {
    /// 0 for PvP, else the chapter.
    pub chapter: u8,
    /// The profession id.
    pub profession: u8,
    /// Each armour slot's dye, by equip-slot id (`0..7`).
    pub colors: [u8; CREATION_DYE_SLOTS],
}

/// The armour slots the preview dyes.
pub const CREATION_DYE_SLOTS: usize = 7;

/// `CtoS 139`'s fields, checked by [`super::Flow::create`]. The name is the
/// player's: `Debug` prints its length.
#[derive(Clone, PartialEq, Eq)]
pub struct CreateRequest {
    /// The name, UTF-16.
    pub name: Vec<u16>,
    /// The appearance.
    pub appearance: u32,
    /// `createFlags` (Reforged `0x1`, Dhuum `0x2`, Melandru `0x4`).
    pub flags: u32,
}

impl std::fmt::Debug for CreateRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CreateRequest")
            .field("name_units", &self.name.len())
            .field("flags", &self.flags)
            .finish_non_exhaustive()
    }
}

/// `StoC 421 Redirect`'s next instance, in the terms of `AtoC 9`'s handoff
/// so the next connect header is built the same way: `map_token` =
/// `words[0]`, `map_id` = `words[2]` (the `EMission`), `player_token` =
/// `words[4]` (what the tokens are is assumed). The tokens and the address are
/// credentials: `Debug` prints the map only.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct GameRedirect {
    /// `words[0]`: the next connect header's `world_id`.
    pub map_token: u32,
    /// `words[2]`: the destination `EMission`.
    pub map_id: u32,
    /// `words[3]`: the destination mission map (`crate::instance`).
    pub mission_map: u32,
    /// `words[1]`: the sign-extended `u8` that sets the current territory; `−3`
    /// keeps it.
    pub territory: u32,
    /// The next game server; `None` for an address family other than IPv4
    /// (the join then fails to connect).
    pub server: Option<SocketAddrV4>,
    /// `words[4]`: the next connect header's `player_hash`.
    pub player_token: u32,
}

impl GameRedirect {
    /// The account link's handoff shape the game connect reads; `trans` 0
    /// (no account transaction answers a redirect).
    #[must_use]
    pub fn handoff(self) -> RedirectClientResponse {
        let address = self.server.map_or(
            NetAddress {
                family: 0,
                port: 0,
                addr: Ipv4Addr::UNSPECIFIED,
            },
            |at| NetAddress {
                family: NetAddress::AF_INET,
                port: at.port(),
                addr: *at.ip(),
            },
        );
        RedirectClientResponse {
            trans: 0,
            map_token: self.map_token,
            map_id: self.map_id,
            address,
            player_token: self.player_token,
        }
    }
}

impl std::fmt::Debug for GameRedirect {
    /// The map only.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GameRedirect")
            .field("map_id", &self.map_id)
            .finish_non_exhaustive()
    }
}

/// `StoC 405`'s fields the map loader takes (`eden_network::game::MapLoad`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapEntry {
    /// Assumed: an archive map file id.
    pub map_file_id: u32,
    /// The spawn point, `(x, y)` in game world space.
    pub spawn: [f32; 2],
    /// The plane / storey.
    pub plane: u16,
}

/// A game-link failure, by kind only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum GameIoError {
    /// The connection or its handshake failed.
    #[error("the game server could not be joined")]
    Connect,
    /// The stream failed or did not decode.
    #[error("the game link failed")]
    Stream,
    /// The link refused one message (not in the world, or past its bound):
    /// nothing was sent and the link stays up.
    #[error("the game link refused the message")]
    Refused,
}

/// The hero deactivate's value for "every hero of mine": one past the last hero
/// (`CtoS 0x1f {hero}`; the party window's Leave button sends it).
pub const ALL_HEROES: u16 = 0x28;

/// What the party window asks the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartyCommand {
    /// `CtoS 175` (the party ready signal): ready or not.
    Signal(bool),
    /// `CtoS 162` (the party leave).
    Leave,
    /// `CtoS 161` (invite by name): the invite edit's name.
    InviteByName(InviteName),
    /// `CtoS 160 {u16}` (invite member): `+` with nothing typed and a player
    /// target.
    InviteMember(u16),
    /// `CtoS 159 {u16}` (invite henchman): the same
    /// with an agent target.
    InviteHenchman(u16),
    /// `CtoS 169` (remove member): kick the player.
    Kick(u32),
    /// `CtoS 168 {u16}` (remove henchman): Kick
    /// on a selected henchman, its agent.
    RemoveHenchman(u16),
    /// `CtoS 31 {u16 EHero}` (hero deactivate):
    /// Kick on a selected hero of one's own, or every hero at once with
    /// [`ALL_HEROES`] (the Leave button).
    HeroDeactivate(u16),
    /// `CtoS 165 {1}`: ask to enter the outpost's mission.
    EnterMission,
    /// `CtoS 165 {0}`: the `485 SelectWarning` dialog's Yes.
    CommitMission,
    /// `CtoS 155` (the hard mode set): the hard mode toggle.
    HardMode(bool),
    /// `CtoS 154` (get redirect list): "Select Mission" on a map
    /// with no list cached yet; `471 RedirectList` answers.
    GetRedirectList,
    /// `CtoS 166 {mission, option value, 0}`: the Select Mission dialog's
    /// Enter.
    SelectMission {
        /// The mission.
        mission: u16,
        /// The option's value.
        value: u32,
    },
    /// `CtoS 152`: the "Guild Battle" button, the party registers.
    BattleRegister,
    /// `CtoS 153`: the battle guide's Cancel, the party withdraws.
    BattleUnregister,
    /// `CtoS 164 {u8, wstr[64]}`: the battle guide's Join or Create.
    SelectBattle {
        /// The battle's list index.
        id: u8,
        /// A new challenge's recipient, else empty.
        name: crate::game_order::WireText<{ crate::game_order::SELECT_BATTLE_UNITS }>,
    },
    /// `CtoS 156 {u16 party}` (the party table's invitation accept):
    /// the join panel's Accept on a
    /// received invitation.
    InviteAccept(u16),
    /// `CtoS 158 {u16 party}`: its Decline.
    InviteDecline(u16),
    /// `CtoS 157 {u16 party}` (the party table's invite cancel):
    /// Kick on a sent invitation.
    InviteCancel(u16),
}

/// The controlled agent's movement order, as the world model hands it to the
/// caller (`crate::world::control`; the walk's `crate::walk::WalkSend`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MoveCommand {
    /// `CtoS 62`: a click's point.
    To(crate::world::OrderMovePos),
    /// `CtoS 61`: the walk's direction.
    Dir(crate::world::control::OrderMoveDir),
    /// `CtoS 71`: where the player stopped.
    Stop(crate::world::control::OrderStop),
    /// `CtoS 64`: turning in place.
    Rotate(crate::world::control::OrderRotate),
}

impl From<crate::walk::WalkSend> for MoveCommand {
    fn from(send: crate::walk::WalkSend) -> Self {
        match send {
            crate::walk::WalkSend::MoveDir(order) => Self::Dir(order),
            crate::walk::WalkSend::Stop(stop) => Self::Stop(stop),
            crate::walk::WalkSend::Rotate(rotate) => Self::Rotate(rotate),
        }
    }
}

/// A typed player name for an invite: at most 19 units (`wstr[20]`). A name
/// is personal data, so `Debug` prints its length only.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct InviteName {
    units: [u16; Self::CAPACITY],
    len: u8,
}

impl InviteName {
    /// The units it holds at most.
    pub const CAPACITY: usize = 19;

    /// The name, or `None` empty or past [`Self::CAPACITY`].
    #[must_use]
    pub fn new(name: &[u16]) -> Option<Self> {
        if name.is_empty() || name.len() > Self::CAPACITY {
            return None;
        }
        let mut units = [0; Self::CAPACITY];
        units.get_mut(..name.len())?.copy_from_slice(name);
        Some(Self {
            units,
            len: u8::try_from(name.len()).ok()?,
        })
    }

    /// The units.
    #[must_use]
    pub fn units(&self) -> &[u16] {
        self.units.get(..usize::from(self.len)).unwrap_or(&[])
    }
}

impl std::fmt::Debug for InviteName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "InviteName([redacted; {}])", self.len)
    }
}

/// The game link. Opened from the account link's [`GameHandoff`]; the
/// connect header built from it is the implementation's (`eden-network`
/// `GameConnectHeader`).
pub trait GameTransport: Send {
    /// The decoded world messages this link carries.
    type World: Send;

    /// Opens the link. A link may return before its connection is up; a
    /// connect that fails later is [`Self::poll`]'s `Connect`.
    ///
    /// # Errors
    ///
    /// [`GameIoError::Connect`].
    fn connect(&mut self, handoff: &GameHandoff) -> Result<(), GameIoError>;

    /// Waits at most `wait` for the next update; `None` when there is none.
    ///
    /// # Errors
    ///
    /// [`GameIoError::Stream`]; [`GameIoError::Connect`] when the connect
    /// [`Self::connect`] started failed.
    fn poll(&mut self, wait: Duration) -> Result<Option<GameUpdate<Self::World>>, GameIoError>;

    /// The played character as the server has told it in the instance this
    /// link is in; `None` while anything of it is missing. Asked at a leave,
    /// before the link closes ([`super::super::own_summary`]).
    fn own_character(&self) -> Option<super::super::own_summary::OwnCharacter> {
        None
    }

    /// Sends the drawn world's stall notice: `CtoS 12` or `13`, no fields
    /// (`crate::world::tracker`). The composition root's world view is its only
    /// caller; the link never sends one on its own timer.
    ///
    /// # Errors
    ///
    /// [`GameIoError::Stream`].
    fn send_stall_notice(&mut self, notice: StallNotice) -> Result<(), GameIoError>;

    /// Sends a chat line, `CtoS 100`:
    /// `text` is the composed line (`crate::chat::compose`), `agent` the
    /// selection of a `/` line, else 0. The text is content: never logged.
    ///
    /// # Errors
    ///
    /// [`GameIoError::Refused`]: nothing sent, the link up;
    /// [`GameIoError::Stream`]: the send failed.
    fn send_chat(&mut self, agent: u32, text: &[u16]) -> Result<(), GameIoError>;

    /// Sends a party command (`crate::party`): `CtoS 175` the signal, or
    /// `CtoS 162` leave.
    ///
    /// # Errors
    ///
    /// As [`Self::send_chat`].
    fn send_party(&mut self, command: PartyCommand) -> Result<(), GameIoError>;

    /// Sends `CtoS 99 AbortRequest`, the cinematic skip button (only on the
    /// player's own press). A link that sends none refuses.
    ///
    /// # Errors
    ///
    /// As [`Self::send_chat`].
    fn send_cinematic_abort(&mut self) -> Result<(), GameIoError> {
        Err(GameIoError::Refused)
    }

    /// The player's text language from here on: named by every load of a
    /// later connect (`CtoS 145`), and told at once with a link up (`148`).
    /// `None` is one the client never tells: the loads name English and
    /// nothing goes out. A failed send is [`Self::poll`]'s. A link that
    /// tells none ignores it.
    fn set_language(&mut self, language: Option<u8>) {
        let _ = language;
    }

    /// Sends the controlled agent's movement order ([`MoveCommand`]). A link
    /// that sends none refuses.
    ///
    /// # Errors
    ///
    /// As [`Self::send_chat`].
    fn send_move(&mut self, command: MoveCommand) -> Result<(), GameIoError> {
        let _ = command;
        Err(GameIoError::Refused)
    }

    /// Sends a skillbar command (`crate::skillbar::SkillbarCommand`): a cast
    /// (`CtoS 70`/`39`). Commands this link does not send are
    /// [`GameIoError::Refused`].
    ///
    /// # Errors
    ///
    /// As [`Self::send_chat`].
    fn send_skill(&mut self, command: crate::skillbar::SkillbarCommand) -> Result<(), GameIoError>;

    /// Sends an item order (`crate::inventory::ItemOrder`). A link that
    /// sends none refuses.
    ///
    /// # Errors
    ///
    /// As [`Self::send_chat`].
    fn send_item(&mut self, command: crate::inventory::ItemOrder) -> Result<(), GameIoError> {
        let _ = command;
        Err(GameIoError::Refused)
    }

    /// Sends the playing character's preference blob, `CtoS 0x45`
    /// (at most 256 bytes).
    /// A link that sends none refuses.
    ///
    /// # Errors
    ///
    /// As [`Self::send_chat`].
    fn send_char_prefs(&mut self, blob: &[u8]) -> Result<(), GameIoError> {
        let _ = blob;
        Err(GameIoError::Refused)
    }

    /// Starts leaving the game server (`CtoS 8`) and returns at once: the
    /// server's close arrives as [`GameUpdate::Closed`], and the flow bounds
    /// the wait ([`super::GAME_LEAVE_WAIT`]) before [`Self::disconnect`].
    ///
    /// # Errors
    ///
    /// [`GameIoError::Stream`]: the send failed (the flow closes the link).
    fn leave(&mut self) -> Result<(), GameIoError>;

    /// Closes the link. Idempotent.
    fn disconnect(&mut self);

    /// Opens the character-creation instance's link from `AtoC 9`'s handoff
    /// (`Session::creation_handoff`). `pvp` is the connect header's last word,
    /// the type picker's `PvP` choice. A link with no creation refuses.
    ///
    /// # Errors
    ///
    /// [`GameIoError::Connect`].
    fn connect_creation(&mut self, handoff: &GameHandoff, pvp: bool) -> Result<(), GameIoError> {
        let _ = (handoff, pvp);
        Err(GameIoError::Connect)
    }

    /// Sends the creation preview (`CtoS 96` + seven `CtoS 132`).
    ///
    /// # Errors
    ///
    /// As [`Self::send_chat`].
    fn send_creation_preview(&mut self, preview: CreationPreview) -> Result<(), GameIoError> {
        let _ = preview;
        Err(GameIoError::Refused)
    }

    /// Sends the create, `CtoS 139`. The answer arrives as
    /// [`GameUpdate::Created`] or [`GameUpdate::CreationRejected`].
    ///
    /// # Errors
    ///
    /// As [`Self::send_chat`].
    fn send_create(&mut self, request: &CreateRequest) -> Result<(), GameIoError> {
        let _ = request;
        Err(GameIoError::Refused)
    }
}
