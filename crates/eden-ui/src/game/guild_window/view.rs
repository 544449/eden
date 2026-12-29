//! What the window shows and what its user actions say.

use eden_client::ui_strings::StringKey;

use crate::game::Notify;

/// The nav's travel button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TravelView {
    /// Its label (`0x1ff`, or `0x200` in the player's own hall).
    pub text: u32,
    /// Live (it disables itself once pressed, until the window reopens).
    pub enabled: bool,
}

/// An invite box's facts (`[GuildInviteEdit]`, the type's table row).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InviteBoxView {
    /// The guild invite type.
    pub kind: u8,
    /// The cost shown.
    pub gold: u32,
    /// The edit's length.
    pub max_chars: u32,
}

/// One roster row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemberRowView {
    /// The host's key for the member.
    pub key: u32,
    /// The current character's name.
    pub name: StringKey,
    /// The status line (none for an invited member).
    pub status: Option<StringKey>,
    /// Online (cream) or not (grey).
    pub online: bool,
    /// Rank 1: the name in the text's own colour.
    pub invited: bool,
}

/// One rank category, of the roster's members or of the alliance's guilds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CategoryView<R = MemberRowView> {
    /// The rank.
    pub rank: u8,
    /// The header.
    pub header: Option<StringKey>,
    /// Collapsed (its rows not listed).
    pub collapsed: bool,
    /// The help line.
    pub help: Option<u32>,
    /// The invite box.
    pub invite: Option<InviteBoxView>,
    /// The rows, in order.
    pub rows: Vec<R>,
}

/// One invitation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvitationView {
    /// The host's key.
    pub key: u32,
    /// The coded text `(0x1fe, 7 name, 8 tag)`.
    pub guild: StringKey,
    /// The coded text `(0x20a, 7 inviter, 11 date)`.
    pub inviter: StringKey,
    /// A guest invitation's time left.
    pub time: Option<StringKey>,
}

/// One invitation list (the invitation list frame).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InviteListView {
    /// The guild invite type.
    pub kind: u8,
    /// The header text.
    pub header: u32,
    /// The accept button's label when shown.
    pub accept: Option<u32>,
    /// The decline button shown.
    pub decline: bool,
    /// The invitations.
    pub rows: Vec<InvitationView>,
}

/// One allied guild.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllyView {
    /// The host's key.
    pub key: u32,
    /// Its name and tag.
    pub title: StringKey,
    /// Its faction points.
    pub faction: StringKey,
    /// When it joined, or was asked in.
    pub joined: Option<StringKey>,
    /// Its cape's picture; none for a guild without one.
    pub cape: Option<u32>,
    /// The buttons shown while it is chosen, by code, and whether each is
    /// enabled.
    pub buttons: Vec<(u32, bool)>,
}

/// The alliance page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AllianceView {
    /// The allies by alliance rank, in order.
    pub categories: Vec<CategoryView<AllyView>>,
    /// The buttons shown with no ally chosen, by code (`ally_button`), and
    /// whether each is enabled.
    pub buttons: Vec<(u32, bool)>,
    /// The leading guild's cape behind the page.
    pub cape: Option<u32>,
    /// The alliance invitations (type 0), while there are any.
    pub invites: Option<InviteListView>,
}

impl AllianceView {
    /// The allies of every category, folded ones too.
    pub fn allies(&self) -> impl Iterator<Item = &AllyView> {
        self.categories.iter().flat_map(|c| &c.rows)
    }
}

/// The MOTD (the motd frame). The text is the guild's own: its `Debug` prints
/// a length only.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct MotdView {
    /// The message's units (shown in the read-only edit).
    pub text: Vec<u16>,
    /// The author line.
    pub author: Option<StringKey>,
    /// Officers and the leader may edit it (`rank > 3`).
    pub can_edit: bool,
}

impl std::fmt::Debug for MotdView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MotdView")
            .field("units", &self.text.len())
            .field("can_edit", &self.can_edit)
            .finish_non_exhaustive()
    }
}

/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuildView {
    /// In a guild (the nav), else the invitations page alone.
    pub guilded: bool,
    /// `TxtGuild`.
    pub title: Option<StringKey>,
    /// `TxtStatus`.
    pub status: Option<StringKey>,
    /// `BtnTravel`, when shown.
    pub travel: Option<TravelView>,
    /// The roster's categories, in order.
    pub categories: Vec<CategoryView>,
    /// The gold the character carries, for the invite boxes' costs.
    pub gold: u32,
    /// The guild's cape behind the roster.
    pub cape: Option<u32>,
    /// The MOTD.
    pub motd: MotdView,
    /// The history's lines, newest first.
    pub history: Vec<StringKey>,
    /// Each history row's date (a short date), by row; a missing one draws the
    /// event alone.
    pub history_dates: Vec<Option<StringKey>>,
    /// The invitation lists of the invitations page, in form order
    /// (`InviteMember` then `InviteGuest`; guilded: the guest list only).
    pub incoming: Vec<InviteListView>,
    /// The alliance page.
    pub alliance: AllianceView,
}

/// Typed text leaving the window: a name or the MOTD. `Debug` prints a
/// length only.
#[derive(Clone, PartialEq, Eq)]
pub struct Typed(pub Vec<u16>);

impl std::fmt::Debug for Typed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Typed([{} units])", self.0.len())
    }
}

/// What a notify did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GuildNotify {
    /// Not this window's.
    Pass(Notify),
    /// Taken, nothing for the host.
    Consumed,
    /// The close box.
    Closed,
    /// A tab chosen (the UI context keeps it).
    Page(usize),
    /// `BtnTravel`.
    Travel,
    /// A category's header (its rank).
    Toggle(u8),
    /// An alliance category folded or unfolded, by its rank.
    ToggleAllies(u8),
    /// A row's menu button: the host answers with `GuildWindow::open_menu`.
    MenuOpen {
        /// The row's key.
        row: u32,
    },
    /// A menu pick.
    MenuPick {
        /// The row's key.
        row: u32,
        /// The entry's value.
        value: u32,
    },
    /// An invite box's `+`.
    Invite {
        /// The guild invite type.
        kind: u8,
        /// The name typed.
        name: Typed,
    },
    /// The confirm's yes.
    PromptYes,
    /// The confirm's no.
    PromptNo,
    /// The error box's button.
    ErrorOk,
    /// The MOTD submitted.
    MotdSubmit(Typed),
    /// An invitation list's accept.
    Accept {
        /// The list's kind.
        kind: u8,
        /// The invitation's key.
        row: u32,
    },
    /// An invitation list's decline.
    Decline {
        /// The list's kind.
        kind: u8,
        /// The invitation's key.
        row: u32,
    },
    /// An alliance button (its code) on the chosen ally.
    Ally {
        /// The button's code.
        code: u32,
        /// The chosen ally's key.
        row: Option<u32>,
    },
}
