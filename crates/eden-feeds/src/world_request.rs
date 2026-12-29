//! What the world's UI asks of the session.

use eden_client::game_order::GameOrder;
use eden_client::inventory::ItemOrder;
use eden_client::session::flow::PartyCommand;
use eden_ui::game::LayoutFile;

/// What the world's UI asks of the session.
#[derive(Clone, PartialEq, Eq)]
#[allow(
    clippy::large_enum_variant,
    reason = "ItemOrder carries the guild MOTD's fixed buffer (GameOrder::GuildSetMotd)"
)]
pub enum WorldRequest {
    /// The dialog's Character Select.
    CharacterSelect,
    /// The dialog's Log Out.
    LogOut,
    /// The chat's line, composed (`crate::chat_feed::compose_line`):
    /// `CtoS 100`'s agent id and text. The text is the player's.
    Chat {
        /// The agent id field.
        agent: u32,
        /// The composed line.
        text: Vec<u16>,
    },
    /// The chat's `/armory` line (OURS, the Armory's preview; never sent).
    Armory(String),
    /// The party window's command: the ready menu, Leave.
    Party(PartyCommand),
    /// The skillbar's cast (`CtoS 70`/`39`).
    Skill(eden_client::skillbar::SkillbarCommand),
    /// The client-control removal on the session's local
    /// player, ahead of the order that called it (a cast, or a world
    /// click's interact / pick up / use / follow): the server drives the
    /// approach to an out-of-range target and the drawn copy follows it.
    /// Nothing is sent.
    StopClientControl,
    /// The inventory's order (`CtoS 105`/`108`/`114`/`117`/`126`).
    Item(ItemOrder),
    /// The cinematic skip button (`CtoS 99 AbortRequest`): the player's own
    /// press only.
    CinematicSkip,
    /// The observer's hide box hides (`true`) or shows the interface, as
    /// the interface toggle does. Nothing is sent.
    InterfaceHidden(bool),
    /// An account or playing-character pref changed in the Options model.
    SavePrefs(crate::options::PrefsChange),
    /// The text language changed: the login server is told (`CtoA 22`).
    Language(u32),
    /// A client window placed: the account's window rows for the session
    /// and the save (the shell keeps the rows and sends the save).
    SaveWindows(AccountWindows),
    /// The friends window's status selector: the player-status set's
    /// friend status (the shell keeps it and sends `CtoA 14`).
    PlayerStatus(u8),
    /// The friends window's add / remove / move / rename: the shell runs it
    /// on its friend table (`FriendTable::request`) and sends what the
    /// table returns (`CtoA 26` / `12` / `27`).
    Friend(eden_client::friends::FriendRequest),
    /// The observer's leave prompt's yes: the map select while observing,
    /// `CtoA 41` for the district (`Flow::redirect_mission`).
    RedirectMission(eden_client::maps::world_map::district::District),
    /// The Reroll window's click: play the roster card `slot`
    /// of the last Play's roster, then `plan`'s follow-ups (the shell keeps
    /// it in `ui_flow::RerollSlot` and leaves the world).
    Reroll {
        /// The roster index.
        slot: usize,
        /// The follow-ups.
        plan: eden_client::qol::reroll::Plan,
    },
    /// "Gather Inventories"' next character: a reroll
    /// to card `slot` with no follow-ups; the shell keeps `scan` for the
    /// world the screens play it in.
    Gather {
        /// The roster index.
        slot: usize,
        /// The scan.
        scan: Box<eden_client::account_inv::gather::Gather>,
    },
}

impl WorldRequest {
    /// [`Self::Item`] of a game order.
    #[must_use]
    pub const fn game(order: GameOrder) -> Self {
        Self::Item(ItemOrder::Game(order))
    }

    /// [`Self::game`] of each of `orders`.
    pub fn games(orders: Vec<GameOrder>) -> impl Iterator<Item = Self> {
        orders.into_iter().map(Self::game)
    }
}

impl std::fmt::Debug for WorldRequest {
    /// The chat line's text is never printed.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CharacterSelect => f.write_str("CharacterSelect"),
            Self::LogOut => f.write_str("LogOut"),
            Self::Party(command) => write!(f, "Party({command:?})"),
            Self::Skill(command) => write!(f, "Skill({command:?})"),
            Self::StopClientControl => f.write_str("StopClientControl"),
            Self::Item(command) => write!(f, "Item({command:?})"),
            Self::CinematicSkip => f.write_str("CinematicSkip"),
            Self::InterfaceHidden(hidden) => write!(f, "InterfaceHidden({hidden})"),
            Self::SavePrefs(_) => f.write_str("SavePrefs"),
            Self::Language(language) => write!(f, "Language({language})"),
            Self::SaveWindows(_) => f.write_str("SaveWindows"),
            Self::PlayerStatus(status) => write!(f, "PlayerStatus({status})"),
            Self::Friend(request) => write!(f, "Friend({request:?})"),
            Self::RedirectMission(to) => write!(f, "RedirectMission({})", to.mission),
            Self::Chat { agent, .. } => f
                .debug_struct("Chat")
                .field("agent", agent)
                .finish_non_exhaustive(),
            Self::Armory(_) => f.write_str("Armory"),
            Self::Reroll { slot, plan } => write!(f, "Reroll({slot}, {plan:?})"),
            Self::Gather { slot, scan } => write!(f, "Gather({slot}, {scan:?})"),
        }
    }
}

/// An account window's placement changed: the session's rows and the
/// account blob's `'w'` entries `(serial, flags, edges)` for the save.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountWindows {
    /// Every account window's row.
    pub rows: LayoutFile,
    /// The same as the blob's entries.
    pub wire: Vec<(u32, u32, [i32; 4])>,
}
